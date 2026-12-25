//! Clima no menu iniciar. Desligado de padrão, porque usa a internet.
//!
//! Só busca quando o menu abre e a última resposta já tem meia hora. A cidade é digitada pela pessoa:
//! nada aqui descobre onde ela está. Dados de Open-Meteo.com (CC BY 4.0).

use gtk::glib;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
const CITIES: &str = "https://geocoding-api.open-meteo.com/v1/search";
pub const SOURCE: &str = "https://open-meteo.com/";
/// Validade de uma resposta, em segundos.
const FRESH: i64 = 30 * 60;

#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Weather {
    /// Quando foi buscado, em segundos desde 1970.
    pub at: i64,
    pub now: f64,
    pub low: f64,
    pub high: f64,
    /// Código da OMM: 0 é céu limpo, 95 é trovoada.
    pub code: i64,
    pub day: bool,
}

impl Weather {
    pub fn fresh(&self, now: i64) -> bool {
        (0..FRESH).contains(&(now - self.at))
    }

    /// Ícone e nome do tempo.
    pub fn sky(&self) -> (&'static str, &'static str) {
        match self.code {
            0 if self.day => ("sun", "Céu limpo"),
            0 => ("moon", "Céu limpo"),
            1 | 2 if self.day => ("cloud-sun", "Poucas nuvens"),
            1 | 2 => ("cloud", "Poucas nuvens"),
            3 => ("cloud", "Nublado"),
            45 | 48 => ("fog", "Neblina"),
            51..=57 => ("rain", "Garoa"),
            61..=67 | 80..=82 => ("rain", "Chuva"),
            71..=77 | 85 | 86 => ("snow", "Neve"),
            95..=99 => ("storm", "Trovoada"),
            _ => ("cloud", "Sem descrição"),
        }
    }
}

pub fn degrees(t: f64) -> String {
    // "-0" seria estranho.
    format!("{}°", (t.round() as i64))
}

fn cache() -> PathBuf {
    glib::user_cache_dir().join("wind/clima")
}

/// O endereço do serviço pode ser trocado nos testes.
fn url(normal: &str) -> String {
    match std::env::var("WIND_CLIMA_TESTE") {
        Ok(base) => format!("{base}{}", if normal == CITIES { "/cidades" } else { "/previsao" }),
        Err(_) => normal.into(),
    }
}

fn get(address: &str, args: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    let mut c = Command::new("curl");
    c.args(["--silent", "--fail", "--compressed", "--max-time", "8", "--max-filesize", "200000", "--user-agent", "Wind", "--get"]);
    for (k, v) in args {
        c.arg("--data-urlencode").arg(format!("{k}={v}"));
    }
    let out = c.arg("--").arg(url(address)).stdin(Stdio::null()).output().map_err(|_| "Falta o programa curl.".to_string())?;
    if !out.status.success() {
        return Err("Sem resposta do serviço de clima.".into());
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "O serviço de clima respondeu algo estranho.".into())
}

/// Busca o tempo agora e guarda. Demora: chame fora da interface.
pub fn fetch(p: &Place) -> Result<Weather, String> {
    // Duas casas bastam para o clima e não dizem o endereço de ninguém.
    let (lat, lon) = (format!("{:.2}", p.lat), format!("{:.2}", p.lon));
    let j = get(
        FORECAST,
        &[
            ("latitude", &lat),
            ("longitude", &lon),
            ("current", "temperature_2m,weather_code,is_day"),
            ("daily", "temperature_2m_max,temperature_2m_min"),
            ("timezone", "auto"),
            ("forecast_days", "1"),
        ],
    )?;
    let w = read(&j, now()).ok_or("O serviço de clima respondeu algo estranho.")?;
    save(p, &w);
    Ok(w)
}

fn read(j: &serde_json::Value, at: i64) -> Option<Weather> {
    let c = &j["current"];
    Some(Weather {
        at,
        now: c["temperature_2m"].as_f64()?,
        low: j["daily"]["temperature_2m_min"][0].as_f64()?,
        high: j["daily"]["temperature_2m_max"][0].as_f64()?,
        code: c["weather_code"].as_i64()?,
        day: c["is_day"].as_i64() != Some(0),
    })
}

pub fn now() -> i64 {
    glib::DateTime::now_utc().map_or(0, |t| t.to_unix())
}

fn save(p: &Place, w: &Weather) {
    let text = format!("{} {} {} {} {} {} {} {}", p.lat, p.lon, w.at, w.now, w.low, w.high, w.code, w.day as u8);
    let path = cache();
    let _ = path.parent().map(std::fs::create_dir_all);
    if let Err(e) = std::fs::write(path, text) {
        eprintln!("wind-shell: clima: {e}");
    }
}

/// A última resposta guardada para este lugar.
pub fn known(p: &Place) -> Option<Weather> {
    parse(&std::fs::read_to_string(cache()).ok()?, p)
}

fn parse(text: &str, p: &Place) -> Option<Weather> {
    let v: Vec<f64> = text.split_whitespace().map_while(|n| n.parse().ok()).collect();
    let [lat, lon, at, now, low, high, code, day] = v[..] else { return None };
    (lat == p.lat && lon == p.lon).then_some(Weather { at: at as i64, now, low, high, code: code as i64, day: day != 0.0 })
}

/// Cidades com esse nome. Demora: chame fora da interface.
pub fn find(name: &str) -> Result<Vec<Place>, String> {
    let j = get(CITIES, &[("name", name.trim()), ("count", "8"), ("language", "pt"), ("format", "json")])?;
    Ok(places(&j))
}

fn places(j: &serde_json::Value) -> Vec<Place> {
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

    #[test]
    fn le_a_previsao() {
        let j = serde_json::json!({
            "current": { "temperature_2m": 23.6, "weather_code": 61, "is_day": 1 },
            "daily": { "temperature_2m_max": [29.1], "temperature_2m_min": [17.8] }
        });
        let w = read(&j, 1000).unwrap();
        assert_eq!((degrees(w.now), degrees(w.low), w.sky()), ("24°".into(), "18°".into(), ("rain", "Chuva")));
        assert!(w.fresh(1000 + 60) && !w.fresh(1000 + 3600) && !w.fresh(500));
        assert!(read(&serde_json::json!({ "error": true }), 0).is_none());
    }

    #[test]
    fn guarda_so_para_o_mesmo_lugar() {
        let here = Place { name: "A".into(), lat: -24.96, lon: -53.46 };
        let text = "-24.96 -53.46 1000 -0.4 -2 5 0 0";
        let w = parse(text, &here).unwrap();
        assert_eq!((w.at, degrees(w.now), w.sky().0), (1000, "0°".into(), "moon"));
        assert!(parse(text, &Place { lat: 1.0, ..here }).is_none());
        assert!(parse("lixo", &Place { name: String::new(), lat: 0.0, lon: 0.0 }).is_none());
    }

    #[test]
    fn nome_da_cidade_com_estado() {
        let j = serde_json::json!({ "results": [
            { "name": "Cascavel", "admin1": "Paraná", "country": "Brasil", "latitude": -24.96, "longitude": -53.46 },
            { "name": "Sem lugar" }
        ] });
        let p = places(&j);
        assert_eq!((p.len(), p[0].name.as_str()), (1, "Cascavel, Paraná, Brasil"));
        assert!(places(&serde_json::json!({})).is_empty());
    }
}
