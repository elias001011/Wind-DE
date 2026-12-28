//! Clima no menu iniciar. Desligado de padrão, porque usa a internet.
//!
//! Só busca quando a pessoa abre o menu ou os detalhes e a resposta guardada venceu. A cidade é digitada:
//! nada aqui descobre onde ela está. Três fontes: Open-Meteo, sem chave, e OpenWeather, com a chave da pessoa,
//! nos pedidos grátis ou na One Call 4.0.

use crate::i18n::{portuguese, tr};
use crate::keyring;
use gtk::glib;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// Nome da chave no chaveiro.
const KEY: &str = "openweather";
/// Validade do tempo de agora e da previsão, em segundos.
const NOW_FRESH: i64 = 30 * 60;
const MORE_FRESH: i64 = 60 * 60;
/// Quantas horas e dias aparecem.
const HOURS: usize = 24;
const DAYS: usize = 7;

/// Como o clima aparece no menu iniciar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    /// Não aparece, e nada é pedido à internet.
    Off,
    /// Quadro ao lado do relógio, ou no lugar dele.
    Card,
    /// Pílula na linha dos botões de sessão.
    Pill,
}

impl Style {
    pub const ALL: [(Style, &str, &str); 3] =
        [(Style::Off, "nao", "Desligado"), (Style::Card, "quadro", "Quadro"), (Style::Pill, "compacto", "Compacto")];
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Source {
    #[default]
    OpenMeteo,
    Free,
    OneCall,
}

impl Source {
    pub const ALL: [(Source, &str, &str); 3] = [
        (Source::OpenMeteo, "open-meteo", "Open-Meteo, sem chave"),
        (Source::Free, "openweather", "OpenWeather grátis"),
        (Source::OneCall, "openweather-onecall", "OpenWeather One Call 4.0"),
    ];

    pub fn needs_key(self) -> bool {
        self != Source::OpenMeteo
    }

    /// O crédito que a licença de cada um pede, com o endereço.
    pub fn credit(self) -> (&'static str, &'static str) {
        match self {
            Source::OpenMeteo => (tr("Dados de Open-Meteo.com"), "https://open-meteo.com/"),
            _ => ("Weather data provided by OpenWeather", "https://openweathermap.org/"),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

impl Place {
    pub fn city(&self) -> &str {
        self.name.split(',').next().unwrap_or(&self.name)
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Now {
    /// Quando foi buscado, em segundos desde 1970.
    pub at: i64,
    pub temp: f64,
    pub feels: f64,
    pub humidity: f64,
    /// Em km/h.
    pub wind: f64,
    /// Código da OMM: 0 é céu limpo, 95 é trovoada.
    pub code: i64,
    pub day: bool,
    /// Só os nomes dos alertas: o texto é outro pedido.
    #[serde(default)]
    pub alerts: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Hour {
    pub at: i64,
    pub temp: f64,
    pub code: i64,
    pub day: bool,
    /// Chance de chuva, de 0 a 100.
    pub rain: f64,
    pub wind: f64,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Day {
    pub at: i64,
    pub low: f64,
    pub high: f64,
    pub code: i64,
    pub rain: f64,
    pub wind: f64,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Alert {
    pub id: String,
    pub event: String,
    pub sender: String,
    pub from: i64,
    pub to: i64,
    pub text: String,
}

/// Tudo que se sabe de um lugar por uma fonte. É o que fica guardado em disco.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    source: Source,
    lat: f64,
    lon: f64,
    /// Diferença do horário de lá para o universal, em segundos.
    pub offset: i64,
    pub now: Option<Now>,
    more_at: i64,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    alerts: Vec<Alert>,
    /// Chuva em mm/h, minuto a minuto, na próxima hora. Só a One Call diz.
    #[serde(default)]
    minutes: Vec<(i64, f64)>,
    /// Nenhum pedido sai antes desta hora.
    wait: i64,
    /// O que deu errado no último pedido.
    pub problem: String,
}

/// Ícone e nome do tempo.
pub fn sky(code: i64, day: bool) -> (&'static str, &'static str) {
    match code {
        0 if day => ("sun", tr("Céu limpo")),
        0 => ("moon", tr("Céu limpo")),
        1 | 2 if day => ("cloud-sun", tr("Poucas nuvens")),
        1 | 2 => ("cloud-moon", tr("Poucas nuvens")),
        3 => ("cloud", tr("Nublado")),
        45 | 48 => ("fog", tr("Neblina")),
        51..=57 => ("rain", tr("Garoa")),
        61..=67 | 80..=82 => ("rain", tr("Chuva")),
        71..=77 | 85 | 86 => ("snow", tr("Neve")),
        95..=99 => ("storm", tr("Trovoada")),
        _ => ("cloud", tr("Sem descrição")),
    }
}

/// Do número da OpenWeather para o da OMM.
fn code(openweather: i64) -> i64 {
    match openweather {
        200..=299 => 95,
        300..=399 => 53,
        511 => 66,
        500..=519 => 63,
        520..=599 => 81,
        600..=699 => 73,
        700..=799 => 45,
        800 => 0,
        801 | 802 => 2,
        803 | 804 => 3,
        _ => -1,
    }
}

pub fn degrees(t: f64) -> String {
    // "-0" seria estranho.
    format!("{}°", t.round() as i64)
}

pub fn now() -> i64 {
    glib::DateTime::now_utc().map_or(0, |t| t.to_unix())
}

impl Report {
    fn new(source: Source, p: &Place) -> Self {
        Report { source, lat: p.lat, lon: p.lon, ..Default::default() }
    }

    /// Quanto falta para poder tentar de novo depois de um erro que passa sozinho.
    pub fn retry(&self, t: i64) -> Option<u32> {
        (!self.problem.is_empty() && self.wait < t + 3600).then(|| (self.wait - t).clamp(1, 3600) as u32)
    }

    /// Falta o tempo de agora, ou ele venceu?
    pub fn wants_now(&self, t: i64) -> bool {
        t >= self.wait && !self.now.as_ref().is_some_and(|n| (0..NOW_FRESH).contains(&(t - n.at)))
    }

    /// Falta a previsão, ou ela venceu?
    pub fn wants_more(&self, t: i64) -> bool {
        t >= self.wait && !(0..MORE_FRESH).contains(&(t - self.more_at))
    }

    /// Alertas citados agora cujo texto ainda não veio.
    fn unread_alerts(&self) -> Vec<String> {
        let ids = self.now.iter().flat_map(|n| &n.alerts);
        ids.filter(|id| !self.alerts.iter().any(|a| a.id == **id)).cloned().collect()
    }

    /// Alertas que ainda valem, com o texto.
    pub fn alerts(&self, t: i64) -> Vec<&Alert> {
        let ids: Vec<&String> = self.now.iter().flat_map(|n| &n.alerts).collect();
        self.alerts.iter().filter(|a| ids.contains(&&a.id) && t < a.to).collect()
    }

    /// Mostrar o sinal de alerta? Sem saber até quando vale, só enquanto a resposta for nova.
    pub fn alarm(&self, t: i64) -> bool {
        !self.alerts(t).is_empty() || (!self.unread_alerts().is_empty() && self.now.as_ref().is_some_and(|n| t - n.at < NOW_FRESH))
    }

    /// Mínima e máxima de hoje, quando se sabe do dia inteiro.
    pub fn today(&self, t: i64) -> Option<(f64, f64)> {
        let d = self.days.iter().find(|d| self.date(d.at) == self.date(t))?;
        // Na previsão de 3 em 3 horas, o dia de hoje vem só com o que falta dele.
        (self.source != Source::Free).then_some((d.low, d.high))
    }

    fn date(&self, t: i64) -> i64 {
        (t + self.offset).div_euclid(86_400)
    }

    /// Dia da semana (1 é segunda) e hora do lugar.
    pub fn local(&self, t: i64) -> (i64, i64) {
        // 1 de janeiro de 1970 foi quinta.
        ((self.date(t) + 3).rem_euclid(7) + 1, (t + self.offset).rem_euclid(86_400) / 3600)
    }

    pub fn is_today(&self, at: i64, t: i64) -> bool {
        self.date(at) == self.date(t)
    }

    /// Quando a chuva começa ou para, se for dentro da próxima hora.
    pub fn soon(&self, t: i64) -> Option<String> {
        let next: Vec<bool> = self.minutes.iter().filter(|m| m.0 > t - 60 && m.0 <= t + 3600).map(|m| m.1 >= 0.1).collect();
        let raining = *next.first()?;
        // Uma pausa curta não conta como fim da chuva.
        let hold = if raining { 5 } else { 1 };
        match (raining, (0..next.len()).find(|&i| next[i..].iter().take(hold).all(|r| *r != raining))) {
            (true, Some(n)) if next.len() - n >= hold => Some(tf!("A chuva para em uns {} minutos", n)),
            (true, _) => Some(tr("Chove durante a próxima hora").into()),
            (false, Some(1)) => Some(tr("Chove em 1 minuto").into()),
            (false, Some(n)) => Some(tf!("Chove em uns {} minutos", n)),
            (false, None) => None,
        }
    }

    pub fn hours_from(&self, t: i64) -> Vec<&Hour> {
        self.hours.iter().filter(|h| h.at > t).take(HOURS).collect()
    }

    pub fn days_from(&self, t: i64) -> Vec<&Day> {
        self.days.iter().filter(|d| self.date(d.at) >= self.date(t)).take(DAYS).collect()
    }
}

// Guardado em disco.

fn cache() -> PathBuf {
    glib::user_cache_dir().join("wind/clima.json")
}

fn save(r: &Report) {
    let path = cache();
    let _ = path.parent().map(std::fs::create_dir_all);
    if let Err(e) = std::fs::write(path, serde_json::to_vec(r).unwrap_or_default()) {
        eprintln!("wind-shell: clima: {e}");
    }
}

/// O mesmo lugar: escrever e ler de volta pode mudar a última casa do número.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// O que está guardado deste lugar e desta fonte. Sem nada, vem vazio.
pub fn known(source: Source, p: &Place) -> Report {
    let kept = std::fs::read(cache()).ok().and_then(|t| serde_json::from_slice::<Report>(&t).ok());
    kept.filter(|r| r.source == source && near(r.lat, p.lat) && near(r.lon, p.lon)).unwrap_or_else(|| Report::new(source, p))
}

/// Esquece a pausa depois de uma chave recusada, porque ela mudou ou a pessoa pediu.
pub fn forget() {
    let _ = std::fs::remove_file(cache());
}

// Pedidos.

#[derive(Debug, PartialEq)]
struct Failure {
    text: String,
    /// Quantos segundos sem tentar de novo. `None` espera a pessoa mudar algo.
    pause: Option<i64>,
}

impl Failure {
    fn new(text: &str, pause: Option<i64>) -> Self {
        Failure { text: text.into(), pause }
    }
}

/// O endereço do serviço pode ser trocado nos testes.
fn url(normal: &str) -> String {
    match std::env::var("WIND_CLIMA_TESTE") {
        Ok(base) => format!("{base}/{}", normal.trim_start_matches("https://").split_once('/').map_or("", |u| u.1)),
        Err(_) => normal.into(),
    }
}

/// O que o curl diz quando não chega a uma resposta, em palavras que dizem o que fazer. O segundo número é a pausa.
fn silence(code: Option<i32>) -> Failure {
    match code {
        // O nome não foi achado: quase sempre é a internet que falta.
        Some(5 | 6) => Failure::new(tr("Sem internet. O clima aparece quando a conexão voltar."), Some(5)),
        Some(35 | 58 | 60 | 77 | 83) => {
            Failure::new(tr("O computador não confiou no serviço de clima. Confira a data e a hora."), Some(30))
        }
        _ => Failure::new(tr("O serviço de clima não respondeu. Tento de novo daqui a pouco."), Some(20)),
    }
}

/// O serviço grátis às vezes falha por um instante: um tropeço ganha mais uma tentativa na hora.
fn get(address: &str, args: &[(&str, &str)]) -> Result<Value, Failure> {
    ask(address, args).or_else(|(f, again)| {
        if !again {
            return Err(f);
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
        ask(address, args).map_err(|(f, _)| f)
    })
}

/// Os dados vão pela entrada do curl, e não como argumento, porque a chave ficaria à vista na lista de processos.
/// Junto do erro vem se vale tentar de novo na hora.
fn ask(address: &str, args: &[(&str, &str)]) -> Result<Value, (Failure, bool)> {
    let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " ");
    let mut config = format!("url = \"{}\"\n", quote(&url(address)));
    for (k, v) in args {
        config += &format!("data-urlencode = \"{}={}\"\n", k, quote(v));
    }
    let mut child = Command::new("curl")
        .args(["--disable", "--silent", "--compressed", "--connect-timeout", "5", "--max-time", "12"])
        .args(["--max-filesize", "500000", "--user-agent", "Wind"])
        .args(["--get", "--write-out", "\n%{http_code}", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| (Failure::new(tr("Falta o programa curl."), Some(60)), false))?;
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(config.as_bytes());
    }
    let out = child.wait_with_output().map_err(|_| (silence(None), false))?;
    if !out.status.success() {
        let code = out.status.code();
        eprintln!("wind-shell: clima: curl saiu com {code:?}");
        // Sem achar o nome ou sem confiar no servidor, tentar de novo na hora não muda nada.
        return Err((silence(code), matches!(code, Some(7 | 16 | 52 | 55 | 56 | 92))));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').ok_or_else(|| (silence(None), true))?;
    if status != "200" {
        eprintln!("wind-shell: clima: resposta {status}");
    }
    match status {
        "200" => {
            serde_json::from_str(body).map_err(|_| (Failure::new(tr("O serviço de clima respondeu algo estranho."), Some(600)), false))
        }
        "401" => Err((Failure::new("401", None), false)),
        "429" => Err((Failure::new(tr("O serviço de clima chegou ao limite de pedidos. Tento de novo em uma hora."), Some(3600)), false)),
        _ if status.starts_with('5') => Err((
            Failure::new(&tf!("O serviço de clima está fora do ar agora (erro {}). Tento de novo daqui a pouco.", status), Some(30)),
            true,
        )),
        _ => Err((Failure::new(&tf!("O serviço de clima recusou o pedido (erro {}).", status), Some(600)), false)),
    }
}

/// Um pedido de cada vez: abrir o menu várias vezes seguidas não repete nada.
static TURN: Mutex<()> = Mutex::new(());

/// Traz o que falta e guarda. `more` pede também a previsão e o texto dos alertas.
/// Demora: chame fora da interface.
pub fn refresh(source: Source, p: &Place, more: bool) -> Report {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = known(source, p);
    let t = now();
    let (n, m, a) = (r.wants_now(t), more && r.wants_more(t), more && t >= r.wait && !r.unread_alerts().is_empty());
    if !(n || m || a) {
        return r;
    }
    let done = match source.needs_key().then(key).transpose() {
        Ok(key) => fetch(&mut r, p, key.as_deref().unwrap_or_default(), n, m, more, t),
        Err(f) => Err(f),
    };
    r.problem.clear();
    r.wait = 0;
    if let Err(f) = done {
        r.problem = f.text;
        r.wait = f.pause.map_or(i64::MAX, |s| t + s);
    }
    save(&r);
    r
}

fn key() -> Result<String, Failure> {
    match keyring::read(KEY) {
        Ok(Some(k)) => Ok(k),
        Ok(None) => Err(Failure::new(tr("Falta a chave do OpenWeather. Ela vai em Configurações, Menu iniciar."), None)),
        Err(keyring::Problem::Locked) => Err(Failure::new(tr("O chaveiro está trancado, e a chave do clima está nele."), Some(60))),
        Err(_) => Err(Failure::new(tr("O chaveiro não respondeu, e a chave do clima está nele."), Some(60))),
    }
}

fn fetch(r: &mut Report, p: &Place, key: &str, now: bool, more: bool, alerts: bool, t: i64) -> Result<(), Failure> {
    // Duas casas bastam para o clima e não dizem o endereço de ninguém.
    let (lat, lon) = (format!("{:.2}", p.lat), format!("{:.2}", p.lon));
    let strange = || Failure::new(tr("O serviço de clima respondeu algo estranho."), Some(600));
    if r.source == Source::OpenMeteo {
        // Aqui tudo vem em um pedido só.
        let args = [
            ("latitude", lat.as_str()),
            ("longitude", &lon),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,wind_speed_10m"),
            ("hourly", "temperature_2m,weather_code,precipitation_probability,wind_speed_10m,is_day"),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max"),
            ("timezone", "auto"),
            ("timeformat", "unixtime"),
            ("forecast_days", "7"),
        ];
        let j = get("https://api.open-meteo.com/v1/forecast", &args)?;
        return open_meteo(r, &j, t).ok_or_else(strange);
    }
    let ask = |path: &str| {
        let args = [
            ("lat", lat.as_str()),
            ("lon", &lon),
            ("units", "metric"),
            ("lang", if portuguese() { "pt_br" } else { "en" }),
            ("appid", key),
        ];
        get(&format!("https://api.openweathermap.org/data/{path}"), &args).map_err(|f| refused(f, path.starts_with("4.0")))
    };
    if r.source == Source::Free {
        if now {
            r.now = Some(free_now(&ask("2.5/weather")?, t).ok_or_else(strange)?);
        }
        if more {
            free_more(r, &ask("2.5/forecast")?).ok_or_else(strange)?;
            r.more_at = t;
        }
        return Ok(());
    }
    if now {
        let j = ask("4.0/onecall/current")?;
        r.offset = j["timezone_offset"].as_i64().unwrap_or(0);
        r.now = Some(one_call_now(&j, t).ok_or_else(strange)?);
    }
    if more {
        // Só a primeira página de cada: as seguintes contam como outros pedidos.
        let j = ask("4.0/onecall/timeline/1h")?;
        r.hours = list(&j).iter().filter_map(one_call_hour).collect();
        let j = ask("4.0/onecall/timeline/1day")?;
        r.days = list(&j).iter().filter_map(one_call_day).collect();
        if r.hours.is_empty() || r.days.is_empty() {
            return Err(strange());
        }
        // Lugar sem radar não tem essa parte: o resto vale do mesmo jeito.
        r.minutes = ask("4.0/onecall/timeline/1min").map(|j| list(&j).iter().filter_map(one_call_minute).collect()).unwrap_or_default();
        r.more_at = t;
    }
    if alerts {
        r.alerts.retain(|a| t < a.to);
        for id in r.unread_alerts().into_iter().filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c))).take(5) {
            let a = get(&format!("https://api.openweathermap.org/data/4.0/onecall/alert/{id}"), &[("appid", key)]);
            r.alerts.extend(alert(&a.map_err(|f| refused(f, true))?, &id));
        }
    }
    Ok(())
}

/// A chave não serviu: diz o porquê mais provável e para de tentar.
fn refused(f: Failure, one_call: bool) -> Failure {
    if f.text != "401" {
        return f;
    }
    Failure::new(
        if one_call {
            tr("Esta chave não tem acesso à One Call. Assine a One Call no site deles ou escolha OpenWeather grátis.")
        } else {
            tr("O OpenWeather recusou a chave. Uma chave nova pode levar até duas horas para funcionar.")
        },
        None,
    )
}

// Respostas.

fn at(list: &Value, i: usize) -> f64 {
    list[i].as_f64().unwrap_or(0.0)
}

fn open_meteo(r: &mut Report, j: &Value, t: i64) -> Option<()> {
    let c = &j["current"];
    r.now = Some(Now {
        at: t,
        temp: c["temperature_2m"].as_f64()?,
        feels: c["apparent_temperature"].as_f64()?,
        humidity: at_or(&c["relative_humidity_2m"]),
        wind: at_or(&c["wind_speed_10m"]),
        code: c["weather_code"].as_i64()?,
        day: c["is_day"].as_i64() != Some(0),
        alerts: Vec::new(),
    });
    r.offset = j["utc_offset_seconds"].as_i64().unwrap_or(0);
    let h = &j["hourly"];
    r.hours = (h["time"].as_array()?.iter().enumerate())
        .filter_map(|(i, time)| {
            Some(Hour {
                at: time.as_i64()?,
                temp: h["temperature_2m"][i].as_f64()?,
                code: h["weather_code"][i].as_i64()?,
                day: h["is_day"][i].as_i64() != Some(0),
                rain: at(&h["precipitation_probability"], i),
                wind: at(&h["wind_speed_10m"], i),
            })
        })
        // Guarda só o que ainda pode aparecer.
        .filter(|h| h.at > t - 3600)
        .take(HOURS + 2)
        .collect();
    let d = &j["daily"];
    r.days = (d["time"].as_array()?.iter().enumerate())
        .filter_map(|(i, time)| {
            Some(Day {
                at: time.as_i64()?,
                low: d["temperature_2m_min"][i].as_f64()?,
                high: d["temperature_2m_max"][i].as_f64()?,
                code: d["weather_code"][i].as_i64()?,
                rain: at(&d["precipitation_probability_max"], i),
                wind: at(&d["wind_speed_10m_max"], i),
            })
        })
        .collect();
    r.more_at = t;
    Some(())
}

fn at_or(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn list(j: &Value) -> &[Value] {
    j["data"].as_array().or(j["list"].as_array()).map_or(&[], |l| l)
}

/// O código do tempo e se é dia, que vem na última letra do nome do ícone.
fn condition(j: &Value) -> Option<(i64, bool)> {
    let w = &j["weather"][0];
    Some((code(w["id"].as_i64()?), !w["icon"].as_str().unwrap_or_default().ends_with('n')))
}

/// De metros por segundo para km/h.
fn kmh(v: &Value) -> f64 {
    at_or(v) * 3.6
}

fn free_now(j: &Value, t: i64) -> Option<Now> {
    let ((code, day), m) = (condition(j)?, &j["main"]);
    let temp = m["temp"].as_f64()?;
    let feels = m["feels_like"].as_f64().unwrap_or(temp);
    Some(Now { at: t, temp, feels, humidity: at_or(&m["humidity"]), wind: kmh(&j["wind"]["speed"]), code, day, alerts: vec![] })
}

/// Previsão de 3 em 3 horas por 5 dias. Os dias saem dela.
fn free_more(r: &mut Report, j: &Value) -> Option<()> {
    r.offset = j["city"]["timezone"].as_i64().unwrap_or(0);
    let mut lows = Vec::new();
    r.hours = list(j)
        .iter()
        .filter_map(|h| {
            let (code, day) = condition(h)?;
            let temp = h["main"]["temp"].as_f64()?;
            lows.push((h["main"]["temp_min"].as_f64().unwrap_or(temp), h["main"]["temp_max"].as_f64().unwrap_or(temp)));
            Some(Hour { at: h["dt"].as_i64()?, temp, code, day, rain: at_or(&h["pop"]) * 100.0, wind: kmh(&h["wind"]["speed"]) })
        })
        .collect();
    let mut days: Vec<Day> = Vec::new();
    for (h, (low, high)) in r.hours.iter().zip(lows) {
        if let Some(d) = days.last_mut().filter(|d| r.date(d.at) == r.date(h.at)) {
            d.low = d.low.min(low);
            d.high = d.high.max(high);
            d.rain = d.rain.max(h.rain);
            d.wind = d.wind.max(h.wind);
            // O pior tempo do dia é o que interessa saber.
            d.code = d.code.max(h.code);
        } else {
            days.push(Day { at: h.at, low, high, code: h.code, rain: h.rain, wind: h.wind });
        }
    }
    r.days = days;
    (!r.hours.is_empty()).then_some(())
}

fn one_call_now(j: &Value, t: i64) -> Option<Now> {
    let c = list(j).first()?;
    let ((code, day), temp) = (condition(c)?, c["temp"].as_f64()?);
    // A lista traz os nomes soltos ou um objeto com o nome.
    let alerts = c["alerts"].as_array().or(j["alerts"].as_array()).cloned().unwrap_or_default();
    let alerts = alerts.iter().filter_map(|a| a.as_str().or(a["id"].as_str()).map(str::to_string)).collect();
    let feels = c["feels_like"].as_f64().unwrap_or(temp);
    Some(Now { at: t, temp, feels, humidity: at_or(&c["humidity"]), wind: kmh(&c["wind_speed"]), code, day, alerts })
}

fn one_call_minute(m: &Value) -> Option<(i64, f64)> {
    Some((m["dt"].as_i64()?, m["precipitation"].as_f64()?))
}

fn one_call_hour(h: &Value) -> Option<Hour> {
    let (code, day) = condition(h)?;
    Some(Hour { at: h["dt"].as_i64()?, temp: h["temp"].as_f64()?, code, day, rain: at_or(&h["pop"]) * 100.0, wind: kmh(&h["wind_speed"]) })
}

fn one_call_day(d: &Value) -> Option<Day> {
    let t = &d["temp"];
    Some(Day {
        at: d["dt"].as_i64()?,
        low: t["min"].as_f64()?,
        high: t["max"].as_f64()?,
        code: condition(d)?.0,
        rain: at_or(&d["pop"]) * 100.0,
        wind: kmh(&d["wind_speed"]),
    })
}

fn alert(j: &Value, id: &str) -> Option<Alert> {
    // A resposta pode vir solta ou dentro de "data", como nos outros pedidos.
    let j = list(j).first().unwrap_or(j);
    let texts = j["description"].as_array().cloned().unwrap_or_default();
    let speaks = |t: &Value, l: &str| t["language"].as_str().is_some_and(|x| x.to_lowercase().starts_with(l));
    let mine = if portuguese() { "pt" } else { "en" };
    let best = texts.iter().find(|t| speaks(t, mine)).or(texts.iter().find(|t| speaks(t, "en"))).or(texts.first());
    let text = best.and_then(|t| t["description"].as_str()).or(j["description"].as_str()).unwrap_or_default();
    let event = j["event"].as_str().unwrap_or(tr("Alerta do tempo"));
    Some(Alert {
        id: id.into(),
        event: event.into(),
        sender: j["sender_name"].as_str().unwrap_or_default().into(),
        from: j["start"].as_i64()?,
        to: j["end"].as_i64()?,
        text: text.trim().into(),
    })
}

// Chave e cidade, para as configurações.

/// Guarda a chave no chaveiro. O erro já vem pronto para mostrar.
pub fn save_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.len() < 16 || key.len() > 128 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(tr("Não parece uma chave do OpenWeather.").into());
    }
    keyring::write(KEY, tr("Chave do OpenWeather (clima da Wind)"), key).map_err(|p| -> String {
        match p {
            keyring::Problem::Missing => {
                tr("Não há chaveiro nesta sessão, e a chave não foi guardada. Instale o gnome-keyring e entre de novo.")
            }
            keyring::Problem::Locked => tr("O chaveiro continuou trancado, e a chave não foi guardada."),
            keyring::Problem::Other => tr("O chaveiro não aceitou a chave, e ela não foi guardada."),
        }
        .into()
    })?;
    forget();
    Ok(())
}

pub fn remove_key() -> Result<(), String> {
    keyring::remove(KEY).map_err(|_| tr("O chaveiro não respondeu.").to_string())?;
    forget();
    Ok(())
}

pub fn has_key() -> bool {
    matches!(keyring::read(KEY), Ok(Some(_)) | Err(keyring::Problem::Locked))
}

/// Cidades com esse nome. Demora: chame fora da interface.
pub fn find(name: &str) -> Result<Vec<Place>, String> {
    let args = [("name", name.trim()), ("count", "8"), ("language", if portuguese() { "pt" } else { "en" }), ("format", "json")];
    get("https://geocoding-api.open-meteo.com/v1/search", &args).map(|j| places(&j)).map_err(|f| f.text)
}

fn places(j: &Value) -> Vec<Place> {
    let all = j["results"].as_array().cloned().unwrap_or_default();
    all.iter()
        .filter_map(|r| {
            let mut name = r["name"].as_str()?.to_string();
            for more in ["admin1", "country"] {
                if let Some(t) = r[more].as_str().filter(|t| !t.is_empty()) {
                    name += &format!(", {t}");
                }
            }
            Some(Place { name, lat: r["latitude"].as_f64()?, lon: r["longitude"].as_f64()? })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn here() -> Place {
        Place { name: "A".into(), lat: -24.96, lon: -53.46 }
    }

    #[test]
    fn a_passing_failure_is_tried_again_soon() {
        let mut r = Report::new(Source::OpenMeteo, &here());
        assert_eq!(r.retry(1000), None);
        (r.problem, r.wait) = ("x".into(), 1020);
        assert_eq!((r.retry(1000), r.retry(2000)), (Some(20), Some(1)));
        // Sem chave, só a pessoa resolve.
        r.wait = i64::MAX;
        assert_eq!(r.retry(1000), None);
        assert!(silence(Some(6)).text.contains("internet") && silence(Some(60)).text.contains("data"));
        // Uma casa a menos na volta do disco ainda é o mesmo lugar.
        assert!(near(-24.956, -24.956000000000003) && !near(-24.956, -24.957));
    }

    #[test]
    fn nothing_goes_out_while_the_answer_is_fresh() {
        let mut r = Report::new(Source::OneCall, &here());
        assert!(r.wants_now(1000) && r.wants_more(100_000));
        r.now = Some(Now { at: 1000, ..Default::default() });
        r.more_at = 1000;
        for t in [1000, 1001, 1000 + NOW_FRESH - 1] {
            assert!(!r.wants_now(t) && !r.wants_more(t));
        }
        assert!(r.wants_now(1000 + NOW_FRESH) && !r.wants_more(1000 + NOW_FRESH));
        assert!(r.wants_more(1000 + MORE_FRESH));
        // O relógio voltou para trás: a resposta "do futuro" não vale.
        assert!(r.wants_now(500));
        // Chave recusada: ninguém tenta de novo sozinho.
        r.wait = i64::MAX;
        assert!(!r.wants_now(1 << 40) && !r.wants_more(1 << 40));
    }

    #[test]
    fn reads_open_meteo() {
        let j = json!({
            "utc_offset_seconds": -10800,
            "current": { "temperature_2m": 23.6, "apparent_temperature": 25.0, "weather_code": 61, "is_day": 1 },
            "hourly": { "time": [96_000, 103_600], "temperature_2m": [20.0, 21.0], "weather_code": [0, 1], "is_day": [0, 1],
                        "precipitation_probability": [10, null], "wind_speed_10m": [5.0, 6.0] },
            "daily": { "time": [97_200], "temperature_2m_max": [29.1], "temperature_2m_min": [17.8], "weather_code": [61] }
        });
        let mut r = Report::new(Source::OpenMeteo, &here());
        open_meteo(&mut r, &j, 100_000).unwrap();
        let n = r.now.clone().unwrap();
        assert_eq!((degrees(n.temp), sky(n.code, n.day)), ("24°".into(), ("rain", "Chuva")));
        assert_eq!((r.hours.len(), r.hours_from(100_000).len()), (1, 1));
        assert_eq!(r.today(100_000), Some((17.8, 29.1)));
        assert!(!r.wants_more(100_000));
        assert!(open_meteo(&mut r, &json!({ "error": true }), 0).is_none());
    }

    #[test]
    fn groups_three_hour_steps_into_days() {
        let step = |dt: i64, t: f64, id: i64, pop: f64| json!({ "dt": dt, "main": { "temp": t }, "weather": [{ "id": id, "icon": "10n" }], "wind": { "speed": 10.0 }, "pop": pop });
        // Às 2h do horário universal ainda é o dia anterior no Brasil.
        let j = json!({ "city": { "timezone": -10800 }, "list": [step(79_200, 20.0, 800, 0.0), step(93_600, 15.0, 500, 0.8), step(100_800, 25.0, 801, 0.1)] });
        let mut r = Report::new(Source::Free, &here());
        free_more(&mut r, &j).unwrap();
        assert_eq!(r.days.len(), 2);
        assert_eq!((r.days[0].low, r.days[0].high, r.days[0].code, r.days[0].rain), (15.0, 20.0, 63, 80.0));
        assert_eq!(r.hours[0].wind, 36.0);
        assert!(!r.hours[0].day);
        assert_eq!(r.today(80_000), None);
    }

    #[test]
    fn reads_one_call_and_its_alerts() {
        let j = json!({ "timezone_offset": -10800, "data": [{ "dt": 1, "temp": 30.2, "feels_like": 33.0, "humidity": 70, "wind_speed": 5.0,
            "weather": [{ "id": 211, "icon": "11d" }], "alerts": ["a1", "a2"] }] });
        let mut r = Report::new(Source::OneCall, &here());
        r.now = one_call_now(&j, 1000);
        assert_eq!((r.now.as_ref().unwrap().code, r.now.as_ref().unwrap().wind), (95, 18.0));
        // Sem o texto ainda, vale só enquanto a resposta for nova.
        assert!(r.alarm(1000) && !r.alarm(1000 + NOW_FRESH));
        let text = json!({ "id": "a1", "sender_name": "INMET", "event": "Tempestade", "start": 900, "end": 5000,
            "description": [{ "language": "en", "description": "Storm" }, { "language": "pt-BR", "description": "Chuva forte" }] });
        r.alerts = vec![alert(&text, "a1").unwrap(), Alert { id: "a2".into(), to: 1500, ..Default::default() }];
        assert!(r.unread_alerts().is_empty());
        assert_eq!(r.alerts(1200).len(), 2);
        assert_eq!(r.alerts(2000)[0].text, "Chuva forte");
        // Vencido some, mesmo com o resto guardado.
        assert!(r.alarm(4999) && !r.alarm(5000));
    }

    #[test]
    fn says_when_the_rain_starts_and_stops() {
        let r = |f: fn(i64) -> f64| Report { minutes: (0..60).map(|i| (i * 60, f(i))).collect(), ..Default::default() };
        assert_eq!(r(|_| 0.0).soon(0), None);
        assert_eq!(r(|i| if i < 12 { 0.0 } else { 2.0 }).soon(0).unwrap(), "Chove em uns 12 minutos");
        assert_eq!(r(|i| if i < 12 { 0.0 } else { 2.0 }).soon(600).unwrap(), "Chove em uns 2 minutos");
        // A pausa do minuto 5 não conta.
        assert_eq!(r(|i| if i < 20 && i != 5 { 2.0 } else { 0.0 }).soon(0).unwrap(), "A chuva para em uns 20 minutos");
        assert_eq!(r(|_| 1.0).soon(0).unwrap(), "Chove durante a próxima hora");
        assert_eq!(r(|_| 1.0).soon(9000), None);
    }

    #[test]
    fn a_refused_key_waits_for_the_person() {
        let f = refused(Failure::new("401", None), true);
        assert!(f.text.contains("grátis") && f.pause.is_none());
        assert!(refused(Failure::new("401", None), false).text.contains("duas horas"));
        assert_eq!(refused(Failure::new("x", Some(1)), true).text, "x");
        assert!(save_key("https://site?appid=1").is_err());
    }

    #[test]
    fn tells_the_local_day() {
        let r = Report { offset: -10800, ..Default::default() };
        // 25 de dezembro de 2026, 2h no horário universal: 23h de quinta no Brasil.
        assert_eq!(r.local(1_798_164_000), (4, 23));
    }

    #[test]
    fn city_with_its_state() {
        let j = json!({ "results": [
            { "name": "Cascavel", "admin1": "Paraná", "country": "Brasil", "latitude": -24.96, "longitude": -53.46 },
            { "name": "Sem lugar" }
        ] });
        let p = places(&j);
        assert_eq!((p.len(), p[0].name.as_str(), p[0].city()), (1, "Cascavel, Paraná, Brasil", "Cascavel"));
        assert!(places(&json!({})).is_empty());
    }
}
