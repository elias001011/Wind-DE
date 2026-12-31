//! Ícones próprios da Wind, desenhados como traços direto no GTK.
//! Assim não dependem do tema instalado e seguem a cor do texto (CSS `color`).

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};
use std::cell::{Cell, RefCell};

/// Desenho em uma grade de 24x24. `stroke` vira linha, `fill` vira área cheia.
#[derive(Clone, Default)]
pub struct Shape {
    pub stroke: String,
    pub fill: String,
    /// Linhas apagadas, para mostrar o que falta (sinal do Wi-Fi).
    pub faint: String,
    /// Partes com cor própria, de trás para a frente. Com elas, o resto não é usado.
    pub paint: Vec<Paint>,
}

/// Uma parte colorida: a cor no tema escuro, no claro, e o caminho.
#[derive(Clone)]
pub struct Paint {
    dark: u32,
    light: u32,
    path: String,
    line: bool,
}

fn shape(stroke: &str, fill: &str) -> Shape {
    // GSK can reject a trailing space after a closed path (e.g. an optional battery badge).
    Shape { stroke: stroke.trim().into(), fill: fill.trim().into(), ..Default::default() }
}

/// Desenho cheio, com os cantos arredondados pelo próprio traço.
fn solid(path: &str) -> Shape {
    shape(path, path)
}

// Small system glyphs use the drawing area, not just the same widget allocation.
const SPEAKER: &str = "M2.5 8 H6.5 L12 3.5 V20.5 L6.5 16 H2.5 Z";
const VOLUME_INNER: &str = "M15.2 7.4 A6 6 0 0 1 15.2 16.6";
const VOLUME_OUTER: &str = "M18 3.9 A10.2 10.2 0 0 1 18 20.1";
const MIC: &str = "M12 3.5 A2.75 2.75 0 0 1 14.75 6.25 V11 A2.75 2.75 0 0 1 9.25 11 V6.25 A2.75 2.75 0 0 1 12 3.5 Z M6 11 A6 6 0 0 0 18 11 M12 17 V20.5 M9 20.5 H15";
const WIFI: &str = "M2.5 8.8 A13.4 13.4 0 0 1 21.5 8.8 M5.8 12.5 A8.8 8.8 0 0 1 18.2 12.5 M9 16 A4.25 4.25 0 0 1 15 16";
const WIFI_DOT: &str = "M13.5 20 A1.5 1.5 0 1 1 10.5 20 A1.5 1.5 0 1 1 13.5 20 Z";
const BELL: &str =
    "M5.5 9.3 A6.5 6.5 0 0 1 18.5 9.3 C18.5 14.2 21 15.7 21 17.5 H3 C3 15.7 5.5 14.2 5.5 9.3 Z M9.8 20 A2.2 2.2 0 0 0 14.2 20";

pub fn named(name: &str) -> Shape {
    match name {
        // Marca provisória: três rajadas de vento que se enrolam na ponta.
        "wind" => shape(
            "M2.5 8.6 H9.2 A2.7 2.7 0 1 0 6.99 4.35 M2.5 12.4 H18 A3.2 3.2 0 1 0 15.38 7.36 M5.5 16.2 H13.2 A2.7 2.7 0 1 1 10.99 20.45",
            "",
        ),
        "terminal" => shape("M5 7.5 L10 12 L5 16.5 M12.5 17 H19", ""),
        "shield" => shape("M12 3.5 L19 6.2 V11.5 C19 16 16 19.2 12 20.7 C8 19.2 5 16 5 11.5 V6.2 Z", ""),
        "bag" => shape("M5 8.5 H19 L18.2 19.5 H5.8 Z M8.5 8.5 V7.5 A3.5 3.5 0 0 1 15.5 7.5 V8.5", ""),
        "download" => shape("M12 4 V15 M7.5 10.8 L12 15.2 L16.5 10.8 M5 19.5 H19", ""),
        "upload" => shape("M12 15.5 V4.5 M7.5 8.7 L12 4.3 L16.5 8.7 M5 19.5 H19", ""),
        "clean" => shape(
            "M20 4 L13.4 10.6 M9.4 8.8 L15.2 14.6 C13.6 18 10.4 20.2 4.8 20.6 L3.4 19.2 C3.8 13.6 6 10.4 9.4 8.8 Z M8.2 20 L10.8 16.4 M4 15.8 L7.6 13.2",
            "",
        ),
        "lines" => shape("M6 7 H18 M6 12 H18 M6 17 H13", ""),
        "search" => shape("M17 10.75 A6.25 6.25 0 1 1 4.5 10.75 A6.25 6.25 0 1 1 17 10.75 Z M15.3 15.3 L20 20", ""),
        "wifi" => shape(WIFI, WIFI_DOT),
        "wired" => shape("M8.8 3 H15.2 V8.5 H8.8 Z M3 15.5 H9.5 V21 H3 Z M14.5 15.5 H21 V21 H14.5 Z M12 8.5 V12 M6.25 15.5 V12 H17.75 V15.5", ""),
        "offline" => shape("M21.3 12 A9.3 9.3 0 1 1 2.7 12 A9.3 9.3 0 1 1 21.3 12 Z M5.4 5.4 L18.6 18.6", ""),
        "volume" => shape(&format!("{SPEAKER} {VOLUME_INNER} {VOLUME_OUTER}"), SPEAKER),
        "volume-low" => Shape { faint: VOLUME_OUTER.into(), ..shape(&format!("{SPEAKER} {VOLUME_INNER}"), SPEAKER) },
        "volume-mute" => shape(&format!("{SPEAKER} M15.5 8 L21.8 16 M21.8 8 L15.5 16"), SPEAKER),
        "sun" => shape(
            "M15.75 12 A3.75 3.75 0 1 1 8.25 12 A3.75 3.75 0 1 1 15.75 12 Z M12 3 V5 M12 19 V21 M3 12 H5 M19 12 H21 M5.64 5.64 L7.05 7.05 M16.95 16.95 L18.36 18.36 M5.64 18.36 L7.05 16.95 M16.95 7.05 L18.36 5.64",
            "",
        ),
        "bluetooth" => shape("M7 7.5 L17 16.5 L12 21 V3 L17 7.5 L7 16.5", ""),
        "energy" => shape("M13 2.5 L3.3 13.5 H11 L10.8 21.5 L20.7 10.5 H13 Z", ""),
        "mic" => shape(MIC, ""),
        "mic-off" => shape(&format!("{MIC} M4 4 L20 20"), ""),
        "capture" => shape(
            "M4 8.5 V6 A2 2 0 0 1 6 4 H8.5 M15.5 4 H18 A2 2 0 0 1 20 6 V8.5 M20 15.5 V18 A2 2 0 0 1 18 20 H15.5 M8.5 20 H6 A2 2 0 0 1 4 18 V15.5",
            "M14.5 12 A2.5 2.5 0 1 1 9.5 12 A2.5 2.5 0 1 1 14.5 12 Z",
        ),
        "camera" => shape(
            "M8.2 6.5 L9.4 4.8 Q9.7 4.4 10.2 4.4 H13.8 Q14.3 4.4 14.6 4.8 L15.8 6.5 H18.5 Q20.5 6.5 20.5 8.5 V17 Q20.5 19 18.5 19 H5.5 Q3.5 19 3.5 17 V8.5 Q3.5 6.5 5.5 6.5 Z M15.4 12.6 A3.4 3.4 0 1 1 8.6 12.6 A3.4 3.4 0 1 1 15.4 12.6 Z",
            "",
        ),
        "video" => shape(
            "M4.75 6.5 H13.75 Q15.75 6.5 15.75 8.5 V15.5 Q15.75 17.5 13.75 17.5 H4.75 Q2.75 17.5 2.75 15.5 V8.5 Q2.75 6.5 4.75 6.5 Z M15.75 10.8 L21.25 7.75 V16.25 L15.75 13.2",
            "",
        ),
        "area" => shape(
            "M4 7.5 V6 Q4 4 6 4 H7.5 M10.5 4 H13.5 M16.5 4 H18 Q20 4 20 6 V7.5 M20 10.5 V13.5 M20 16.5 V18 Q20 20 18 20 H16.5 M13.5 20 H10.5 M7.5 20 H6 Q4 20 4 18 V16.5 M4 13.5 V10.5",
            "",
        ),
        "pointer" => shape("M6 4 L18.5 12.2 L12.6 13.3 L9.4 18.6 Z", ""),
        "stop" => shape("", "M8 6.5 H16 Q17.5 6.5 17.5 8 V16 Q17.5 17.5 16 17.5 H8 Q6.5 17.5 6.5 16 V8 Q6.5 6.5 8 6.5 Z"),
        "plane" => shape(
            "M10.4 5 A1.6 1.6 0 0 1 13.6 5 V9.4 L20.5 13.6 V15.6 L13.6 13.5 V17.8 L15.8 19.4 V21 L12 20 L8.2 21 V19.4 L10.4 17.8 V13.5 L3.5 15.6 V13.6 L10.4 9.4 Z",
            "",
        ),
        "down" => shape("M3 7.5 L12 16.5 L21 7.5", ""),
        "up" => shape("M3 16.5 L12 7.5 L21 16.5", ""),
        "bell" => shape(BELL, ""),
        "bell-off" => shape(&format!("{BELL} M4 4 L20 20"), ""),
        "window" => shape(
            "M5.5 4.5 H18.5 Q20.5 4.5 20.5 6.5 V17.5 Q20.5 19.5 18.5 19.5 H5.5 Q3.5 19.5 3.5 17.5 V6.5 Q3.5 4.5 5.5 4.5 Z M3.5 9 H20.5",
            "",
        ),
        "split" => shape("M5.5 4 H18.5 Q20 4 20 5.5 V18.5 Q20 20 18.5 20 H5.5 Q4 20 4 18.5 V5.5 Q4 4 5.5 4 Z M12 4 V20", ""),
        "expand" => shape(
            "M4.5 9 V6 Q4.5 4.5 6 4.5 H9 M15 4.5 H18 Q19.5 4.5 19.5 6 V9 M19.5 15 V18 Q19.5 19.5 18 19.5 H15 M9 19.5 H6 Q4.5 19.5 4.5 18 V15",
            "",
        ),
        "gap" => {
            shape("M9 4.5 V19.5 M15 4.5 V19.5 M2.5 12 H6.5 M17.5 12 H21.5 M4.5 9.5 L2.5 12 L4.5 14.5 M19.5 9.5 L21.5 12 L19.5 14.5", "")
        }
        "access" => shape("M12 3 a1.6 1.6 0 1 0 0.01 0 Z M4.5 8.5 Q12 11 19.5 8.5 M12 9.8 V14.5 M12 14.5 L8.5 21 M12 14.5 L15.5 21", ""),
        "text" => shape("M3 18.5 L8 5.5 L13 18.5 M4.8 14 H11.2 M15 18.5 L18 10.5 L21 18.5 M16 16 H20", ""),
        "font" => shape("M5 7 V5 H19 V7 M12 5 V19 M9.5 19 H14.5", ""),
        "music" => shape(
            "M8.7 18.3 V5 L21 2.8 V16.1 M8.7 18.3 a2.8 2.8 0 1 1 -5.6 0 a2.8 2.8 0 1 1 5.6 0 M21 16.1 a2.8 2.8 0 1 1 -5.6 0 a2.8 2.8 0 1 1 5.6 0",
            "",
        ),
        "hash" => shape("M5 9 H20 M4 15 H19 M10 4 L8 20 M16 4 L14 20", ""),
        "close" => shape("M6.5 6.5 L17.5 17.5 M17.5 6.5 L6.5 17.5", ""),
        "battery-low" => shape(
            "M4.5 5.5 H18 A1.5 1.5 0 0 1 19.5 7 V17 A1.5 1.5 0 0 1 18 18.5 H4.5 A1.5 1.5 0 0 1 3 17 V7 A1.5 1.5 0 0 1 4.5 5.5 Z M22 10.8 V13.2 M11.25 9.6 V12.2 M11.25 14.3 V14.4",
            "",
        ),
        "palette" => shape(
            "M12 3.5 A8.5 8.5 0 0 0 12 20.5 C13.2 20.5 13.9 19.7 13.9 18.7 C13.9 17.6 13 17.4 13 16.4 C13 15.4 13.8 14.8 14.8 14.8 H16.8 C19 14.8 20.5 13.3 20.5 11 C20.5 6.7 16.6 3.5 12 3.5 Z",
            "M8.8 12.6 A1.2 1.2 0 1 1 6.4 12.6 A1.2 1.2 0 1 1 8.8 12.6 Z M10.4 8.3 A1.2 1.2 0 1 1 8 8.3 A1.2 1.2 0 1 1 10.4 8.3 Z M14.9 7.1 A1.2 1.2 0 1 1 12.5 7.1 A1.2 1.2 0 1 1 14.9 7.1 Z M18.2 10.1 A1.2 1.2 0 1 1 15.8 10.1 A1.2 1.2 0 1 1 18.2 10.1 Z",
        ),
        "monitor" => shape(
            "M4.4 3.5 H19.6 A1.7 1.7 0 0 1 21.3 5.2 V14.3 A1.7 1.7 0 0 1 19.6 16 H4.4 A1.7 1.7 0 0 1 2.7 14.3 V5.2 A1.7 1.7 0 0 1 4.4 3.5 Z M12 16 V20.5 M8 20.5 H16",
            "",
        ),
        "play" => shape("M8.5 5.5 L18 12 L8.5 18.5 Z", "M8.5 5.5 L18 12 L8.5 18.5 Z"),
        "pause" => shape("M8.5 6 V18 M15.5 6 V18", "M7.6 6 H9.4 V18 H7.6 Z M14.6 6 H16.4 V18 H14.6 Z"),
        "skip" => solid("M5.8 5.8 L14.6 12 L5.8 18.2 Z M17.2 5.8 H18.2 V18.2 H17.2 Z"),
        "skip-back" => solid("M18.2 5.8 L9.4 12 L18.2 18.2 Z M5.8 5.8 H6.8 V18.2 H5.8 Z"),
        "shuffle" => shape(
            "M4 7 H7.5 C11 7 13 17 16.5 17 H20 M4 17 H7.5 C8.9 17 10 15.6 11 13.9 M13 10.1 C14 8.4 15.1 7 16.5 7 H20 M17.3 4.3 L20 7 L17.3 9.7 M17.3 14.3 L20 17 L17.3 19.7",
            "",
        ),
        "repeat" => shape(
            "M5 11.5 V10 A3.5 3.5 0 0 1 8.5 6.5 H19 M16.3 3.8 L19 6.5 L16.3 9.2 M19 12.5 V14 A3.5 3.5 0 0 1 15.5 17.5 H5 M7.7 14.8 L5 17.5 L7.7 20.2",
            "",
        ),
        "repeat-one" => shape(
            "M5 11.5 V10 A3.5 3.5 0 0 1 8.5 6.5 H19 M16.3 3.8 L19 6.5 L16.3 9.2 M19 12.5 V14 A3.5 3.5 0 0 1 15.5 17.5 H5 M7.7 14.8 L5 17.5 L7.7 20.2 M10.9 10.9 L12.3 10 V14",
            "",
        ),
        "usb" => shape("M7 10.5 H17 V18.5 A2 2 0 0 1 15 20.5 H9 A2 2 0 0 1 7 18.5 Z M9 10.5 V3.5 H15 V10.5 M11 6.8 V6.9 M13 6.8 V6.9", ""),
        "eject" => shape("M5.5 13.5 L12 5.5 L18.5 13.5 Z M5.5 18.5 H18.5", ""),
        "mail" => shape(
            "M5.5 5.5 H18.5 A1.5 1.5 0 0 1 20 7 V17 A1.5 1.5 0 0 1 18.5 18.5 H5.5 A1.5 1.5 0 0 1 4 17 V7 A1.5 1.5 0 0 1 5.5 5.5 Z M4.4 7.2 L12 13 L19.6 7.2",
            "",
        ),
        "image" => shape(
            "M5.5 5 H18.5 A1.5 1.5 0 0 1 20 6.5 V17.5 A1.5 1.5 0 0 1 18.5 19 H5.5 A1.5 1.5 0 0 1 4 17.5 V6.5 A1.5 1.5 0 0 1 5.5 5 Z M4.4 17.8 L9.6 12.2 L13 15.8 L15.6 13.2 L19.8 17.4 M15.6 8.6 a1.1 1.1 0 1 0 0.01 0 Z",
            "",
        ),
        "file" => shape(
            "M7.5 3.5 H13.5 L18.5 8.5 V19 A1.5 1.5 0 0 1 17 20.5 H7.5 A1.5 1.5 0 0 1 6 19 V5 A1.5 1.5 0 0 1 7.5 3.5 Z M13.5 3.5 V8.5 H18.5",
            "",
        ),
        "alert" => shape("M12 4 L20.8 19.5 H3.2 Z M12 9.8 V14 M12 16.7 V16.8", ""),
        "disk" => {
            shape("M6.5 5.5 H17.5 L20.5 13 V17.5 A1.5 1.5 0 0 1 19 19 H5 A1.5 1.5 0 0 1 3.5 17.5 V13 Z M3.5 13 H20.5 M16.8 16 V16.1", "")
        }
        "history" => shape("M4.5 12 A7.5 7.5 0 1 0 6.7 6.7 L4.5 8.9 M4.5 4.5 V8.9 H8.9 M12 7.8 V12 L15 13.8", ""),
        "trash" => shape("M4.5 7 H19.5 M9.5 7 V4.5 H14.5 V7 M6.3 7 L7.3 19.8 H16.7 L17.7 7 M10.2 10.8 V16 M13.8 10.8 V16", ""),
        "startup" => shape("M9 5.5 L18.5 12 L9 18.5 Z M5 5.5 V18.5", ""),
        "dock" => shape(
            "M5.5 4.5 H18.5 A1.5 1.5 0 0 1 20 6 V18 A1.5 1.5 0 0 1 18.5 19.5 H5.5 A1.5 1.5 0 0 1 4 18 V6 A1.5 1.5 0 0 1 5.5 4.5 Z M4 14.8 H20",
            "",
        ),
        "layers" => shape("M12 2.6 L21.25 7.7 L12 12.8 L2.75 7.7 Z M3.25 12.2 L12 17 L20.75 12.2 M3.25 16.6 L12 21.4 L20.75 16.6", ""),
        "hide" => shape(
            "M9.9 5.6 A9 9 0 0 1 12 5.4 C17 5.4 20 9.6 20.8 12 A11 11 0 0 1 18.6 15.2 M14.3 14.5 A3.2 3.2 0 0 1 9.6 9.8 M6.6 7.2 A12 12 0 0 0 3.2 12 C4 14.4 7 18.6 12 18.6 A9 9 0 0 0 16.6 17.3 M4.5 4.5 L19.5 19.5",
            "",
        ),
        "star" => shape("M12 3.8 L14.5 9.1 L20.3 9.8 L16 13.8 L17.1 19.6 L12 16.7 L6.9 19.6 L8 13.8 L3.7 9.8 L9.5 9.1 Z", ""),
        "starred" => shape(
            "M12 3.8 L14.5 9.1 L20.3 9.8 L16 13.8 L17.1 19.6 L12 16.7 L6.9 19.6 L8 13.8 L3.7 9.8 L9.5 9.1 Z",
            "M12 3.8 L14.5 9.1 L20.3 9.8 L16 13.8 L17.1 19.6 L12 16.7 L6.9 19.6 L8 13.8 L3.7 9.8 L9.5 9.1 Z",
        ),
        "thermometer" => shape(
            "M14.5 14.2 V6 A2.5 2.5 0 0 0 9.5 6 V14.2 A4 4 0 1 0 14.5 14.2 Z M12 9.5 V16.6",
            "M13.6 17.2 A1.6 1.6 0 1 1 10.4 17.2 A1.6 1.6 0 1 1 13.6 17.2 Z",
        ),
        "cloud" => shape("M7.2 18.5 H17 A3.7 3.7 0 0 0 17.6 11.15 A5.6 5.6 0 0 0 6.9 10.4 A4.1 4.1 0 0 0 7.2 18.5 Z", ""),
        "cloud-sun" => shape(
            "M9.4 19.5 H17.4 A3.2 3.2 0 0 0 17.9 13.15 A4.8 4.8 0 0 0 8.8 12.6 A3.5 3.5 0 0 0 9.4 19.5 Z M5.2 11.4 A4 4 0 1 1 11.6 6.9 M8.6 1.8 V3 M3.2 4 L4 4.8 M1.4 9.3 H2.6 M14 4 L13.2 4.8",
            "",
        ),
        "rain" => shape(
            "M7.2 14.8 H17 A3.5 3.5 0 0 0 17.6 7.85 A5.6 5.6 0 0 0 6.9 7.1 A3.9 3.9 0 0 0 7.2 14.8 Z M8.5 17.8 L7.5 20.6 M12.4 17.8 L11.4 20.6 M16.3 17.8 L15.3 20.6",
            "",
        ),
        "storm" => shape(
            "M7.2 14.8 H17 A3.5 3.5 0 0 0 17.6 7.85 A5.6 5.6 0 0 0 6.9 7.1 A3.9 3.9 0 0 0 7.2 14.8 Z M12.8 12.2 L10.4 16.6 H13.6 L11.2 21",
            "",
        ),
        "snow" => shape(
            "M7.2 14.8 H17 A3.5 3.5 0 0 0 17.6 7.85 A5.6 5.6 0 0 0 6.9 7.1 A3.9 3.9 0 0 0 7.2 14.8 Z",
            "M8.6 17.4 a1.1 1.1 0 1 0 0.01 0 Z M12.2 19.4 a1.1 1.1 0 1 0 0.01 0 Z M15.8 17.4 a1.1 1.1 0 1 0 0.01 0 Z",
        ),
        "fog" => shape("M7.4 13 A3.6 3.6 0 0 1 6.9 6.6 A5.4 5.4 0 0 1 17.3 7.4 A3.2 3.2 0 0 1 17.8 13 M4 16.4 H20 M7 19.8 H17", ""),
        "clock" => shape("M20.5 12 A8.5 8.5 0 1 1 3.5 12 A8.5 8.5 0 1 1 20.5 12 Z M12 7 V12 L15.3 14", ""),
        "grid" => shape("M5 5 H10 V10 H5 Z M14 5 H19 V10 H14 Z M5 14 H10 V19 H5 Z M14 14 H19 V19 H14 Z", ""),
        "sort" => shape("M7 5 V19 M4 16 L7 19 L10 16 M14 10 L16.5 4.5 L19 10 M14.8 8.3 H18.2 M14 14 H19 L14 19.5 H19", ""),
        "folder" => shape(
            "M3.5 7 A1.5 1.5 0 0 1 5 5.5 H9.2 L11.4 8 H19 A1.5 1.5 0 0 1 20.5 9.5 V17 A1.5 1.5 0 0 1 19 18.5 H5 A1.5 1.5 0 0 1 3.5 17 Z",
            "",
        ),
        "super" => shape(
            "M9 9 V6.7 A2.3 2.3 0 1 0 6.7 9 H17.3 A2.3 2.3 0 1 0 15 6.7 V17.3 A2.3 2.3 0 1 0 17.3 15 H6.7 A2.3 2.3 0 1 0 9 17.3 Z",
            "",
        ),
        "pin" => shape(
            "M12 21 C12 21 18.5 14.8 18.5 10 A6.5 6.5 0 0 0 5.5 10 C5.5 14.8 12 21 12 21 Z M14.3 10 A2.3 2.3 0 1 1 9.7 10 A2.3 2.3 0 1 1 14.3 10 Z",
            "",
        ),
        "info" => shape("M20.5 12 A8.5 8.5 0 1 1 3.5 12 A8.5 8.5 0 1 1 20.5 12 Z M12 11 V16.2 M12 7.8 V7.9", ""),
        "settings" => shape(
            "M4 7 H13 M17.6 7 H20 M4 17 H6.4 M11 17 H20 M17.6 7 A2.3 2.3 0 1 1 13 7 A2.3 2.3 0 1 1 17.6 7 Z M11 17 A2.3 2.3 0 1 1 6.4 17 A2.3 2.3 0 1 1 11 17 Z",
            "",
        ),
        "minus" => shape("M5.5 12 H18.5", ""),
        "square" => shape(
            "M7.5 6 H16.5 A1.5 1.5 0 0 1 18 7.5 V16.5 A1.5 1.5 0 0 1 16.5 18 H7.5 A1.5 1.5 0 0 1 6 16.5 V7.5 A1.5 1.5 0 0 1 7.5 6 Z",
            "",
        ),
        "plus" => shape("M12 5 V19 M5 12 H19", ""),
        "up-down" => shape("M7.5 9.5 L12 5 L16.5 9.5 M7.5 14.5 L12 19 L16.5 14.5", ""),
        "battery" => shape(
            "M4.5 5.5 H18 A1.5 1.5 0 0 1 19.5 7 V17 A1.5 1.5 0 0 1 18 18.5 H4.5 A1.5 1.5 0 0 1 3 17 V7 A1.5 1.5 0 0 1 4.5 5.5 Z M22 10.8 V13.2 M7 10.2 V13.8 M10.8 10.2 V13.8",
            "",
        ),
        "plug" => shape("M9 3.5 V8 M15 3.5 V8 M6.8 8 H17.2 V11.5 A4.2 4.2 0 0 1 13 15.7 H11 A4.2 4.2 0 0 1 6.8 11.5 Z M12 15.7 V20.5", ""),
        "laptop" => shape("M6.5 5.5 H17.5 A1.5 1.5 0 0 1 19 7 V15 H5 V7 A1.5 1.5 0 0 1 6.5 5.5 Z M3 18.5 H21 L19 15 H5 Z", ""),
        "leaf" => shape("M3 21 C3 21 6 13.5 13 10 M5 17 C2.3 10.5 6.3 3.2 21 2.8 C21.7 13.5 15.1 21.2 5 17 Z", ""),
        "gauge" => shape("M5.6 18 A8.7 8.7 0 1 1 18.4 18 M12 13 L15.6 8.8", ""),
        "scale" => shape("M4.5 10 V4.5 H10 M4.5 4.5 L10.5 10.5 M19.5 14 V19.5 H14 M19.5 19.5 L13.5 13.5", ""),
        "chip" => shape(
            "M7.5 6 H16.5 A1.5 1.5 0 0 1 18 7.5 V16.5 A1.5 1.5 0 0 1 16.5 18 H7.5 A1.5 1.5 0 0 1 6 16.5 V7.5 A1.5 1.5 0 0 1 7.5 6 Z M9.8 9.8 H14.2 V14.2 H9.8 Z M9.5 3 V6 M14.5 3 V6 M9.5 18 V21 M14.5 18 V21 M3 9.5 H6 M3 14.5 H6 M18 9.5 H21 M18 14.5 H21",
            "",
        ),
        "package" => shape("M12 3.3 L19.8 7.5 V16.5 L12 20.7 L4.2 16.5 V7.5 Z M4.4 7.6 L12 11.8 L19.6 7.6 M12 11.8 V20.5", ""),
        "app" => shape(
            "M6 4.5 H18 A1.5 1.5 0 0 1 19.5 6 V18 A1.5 1.5 0 0 1 18 19.5 H6 A1.5 1.5 0 0 1 4.5 18 V6 A1.5 1.5 0 0 1 6 4.5 Z M4.5 9 H19.5 M7.3 6.8 H7.4 M9.8 6.8 H9.9",
            "",
        ),
        "headset" => shape(
            "M4 15 V12 A8 8 0 0 1 20 12 V15 M4 14 H7 V20 H5.5 A1.5 1.5 0 0 1 4 18.5 Z M20 14 H17 V20 H18.5 A1.5 1.5 0 0 0 20 18.5 Z",
            "",
        ),
        "gamepad" => shape(
            "M8 7.5 H16 A5 5 0 0 1 20.9 11.6 L21.4 15 A2.6 2.6 0 0 1 17 17 L15.2 15 H8.8 L7 17 A2.6 2.6 0 0 1 2.6 15 L3.1 11.6 A5 5 0 0 1 8 7.5 Z M8.5 9.8 V12.6 M7.1 11.2 H9.9 M15.8 11.2 H15.9",
            "",
        ),
        "contrast" => shape("M12 3.8 A8.2 8.2 0 1 1 11.99 3.8 Z", "M12 3.8 A8.2 8.2 0 0 1 12 20.2 Z"),
        "glow" => shape(
            "M4.5 11.5 H19.5 A1.5 1.5 0 0 1 21 13 V18.5 A1.5 1.5 0 0 1 19.5 20 H4.5 A1.5 1.5 0 0 1 3 18.5 V13 A1.5 1.5 0 0 1 4.5 11.5 Z M8.5 16 H15.5 M12 3.8 V7.8 M6.2 5.2 L7.8 8.4 M17.8 5.2 L16.2 8.4",
            "",
        ),
        "keyboard" => shape(
            "M4 5 H20 A1.5 1.5 0 0 1 21.5 6.5 V17.5 A1.5 1.5 0 0 1 20 19 H4 A1.5 1.5 0 0 1 2.5 17.5 V6.5 A1.5 1.5 0 0 1 4 5 Z M6.8 9 H6.9 M10.2 9 H10.3 M13.7 9 H13.8 M17.1 9 H17.2 M8 15 H16",
            "",
        ),
        "mouse" => shape("M12 3.5 A5.5 5.5 0 0 1 17.5 9 V15 A5.5 5.5 0 0 1 6.5 15 V9 A5.5 5.5 0 0 1 12 3.5 Z M12 7.5 V10.5", ""),
        "phone" => shape(
            "M8.5 3.5 H15.5 A1.5 1.5 0 0 1 17 5 V19 A1.5 1.5 0 0 1 15.5 20.5 H8.5 A1.5 1.5 0 0 1 7 19 V5 A1.5 1.5 0 0 1 8.5 3.5 Z M11 17.5 H13",
            "",
        ),
        "wifi-1" => Shape { faint: WIFI.into(), ..shape("", WIFI_DOT) },
        "wifi-2" => Shape { faint: WIFI.into(), ..shape("M9 16 A4.25 4.25 0 0 1 15 16", WIFI_DOT) },
        "wifi-3" => Shape { faint: WIFI.into(), ..shape("M5.8 12.5 A8.8 8.8 0 0 1 18.2 12.5 M9 16 A4.25 4.25 0 0 1 15 16", WIFI_DOT) },
        "next" => shape("M9.5 5.5 L16 12 L9.5 18.5", ""),
        "back" => shape("M14.5 5.5 L8 12 L14.5 18.5", ""),
        "check" => shape("M5 12.5 L10 17.5 L19 7", ""),
        "lock" => shape("M6 11 H18 V20 H6 Z M8.5 11 V8 A3.5 3.5 0 0 1 15.5 8 V11", ""),
        "user" => shape("M12 4 A4 4 0 1 1 11.99 4 Z M4.8 20 A7.2 6 0 0 1 19.2 20", ""),
        "printer" => shape(
            "M7.5 8.5 V4 H16.5 V8.5 M7.5 16.5 H5.5 A1.5 1.5 0 0 1 4 15 V10 A1.5 1.5 0 0 1 5.5 8.5 H18.5 A1.5 1.5 0 0 1 20 10 V15 A1.5 1.5 0 0 1 18.5 16.5 H16.5 M7.5 13.5 H16.5 V20 H7.5 Z",
            "",
        ),
        "more" => shape("", "M6 10.4 A1.6 1.6 0 1 1 5.99 10.4 Z M12 10.4 A1.6 1.6 0 1 1 11.99 10.4 Z M18 10.4 A1.6 1.6 0 1 1 17.99 10.4 Z"),
        "restart" => shape("M19.5 12 A7.5 7.5 0 1 1 17.3 6.7 L19.5 8.9 M19.5 4.5 V8.9 H15.1", ""),
        "power" => shape("M12 3.5 V11.5 M7.05 6.8 A7.6 7.6 0 1 0 16.95 6.8", ""),
        "moon" => shape("M20 14.2 A8.3 8.3 0 1 1 9.8 4 A6.6 6.6 0 0 0 20 14.2 Z", ""),
        "exit" => shape("M10 4 H6 A2 2 0 0 0 4 6 V18 A2 2 0 0 0 6 20 H10 M9.5 12 H20 M15.8 7.8 L20 12 L15.8 16.2", ""),
        "globe" => shape(
            "M20.5 12 A8.5 8.5 0 1 1 3.5 12 A8.5 8.5 0 1 1 20.5 12 Z M3.5 12 H20.5 M12 3.5 C15 6.5 15 17.5 12 20.5 C9 17.5 9 6.5 12 3.5",
            "",
        ),
        _ => Shape::default(),
    }
}

/// Desenho em cores do tempo, para o clima. Os nomes são os de `weather::sky`.
pub fn sky(name: &str) -> Shape {
    const SUN: (u32, u32) = (0xffc53d, 0xf5a800);
    const MOON: (u32, u32) = (0xf3dc9c, 0xd9a82e);
    const CLOUD: (u32, u32) = (0xe6e9f0, 0xaeb8c8);
    const SHADE: (u32, u32) = (0x9aa3b5, 0x8792a6);
    const WATER: (u32, u32) = (0x5cb0ff, 0x2a86dd);
    const ICE: (u32, u32) = (0xa9dcff, 0x5eaee6);
    // A nuvem inteira, a menor (na frente do sol) e a mais alta (com algo caindo dela).
    const FRONT: &str = "M9.6 20 H18.2 A3.3 3.3 0 0 0 18.7 13.45 A5 5 0 0 0 9.1 12.85 A3.6 3.6 0 0 0 9.6 20 Z";
    const LEFT: &str = "M6.6 20 H15.6 A3.4 3.4 0 0 0 16.1 13.25 A5.1 5.1 0 0 0 6.2 12.65 A3.7 3.7 0 0 0 6.6 20 Z";
    const HIGH: &str = "M7.2 14.8 H17 A3.5 3.5 0 0 0 17.6 7.85 A5.6 5.6 0 0 0 6.9 7.1 A3.9 3.9 0 0 0 7.2 14.8 Z";
    let part = |(dark, light), path: &str, line| Paint { dark, light, path: path.into(), line };
    let fill = |c, path| part(c, path, false);
    let line = |c, path| part(c, path, true);
    let paint = match name {
        "sun" => vec![
            fill(SUN, "M16.8 12 A4.8 4.8 0 1 1 7.2 12 A4.8 4.8 0 1 1 16.8 12 Z"),
            line(
                SUN,
                "M12 2.6 V3.9 M12 20.1 V21.4 M2.6 12 H3.9 M20.1 12 H21.4 M5.35 5.35 L6.27 6.27 M17.73 17.73 L18.65 18.65 M5.35 18.65 L6.27 17.73 M17.73 6.27 L18.65 5.35",
            ),
        ],
        "moon" => vec![fill(MOON, "M20 14.2 A8.3 8.3 0 1 1 9.8 4 A6.6 6.6 0 0 0 20 14.2 Z")],
        "cloud-sun" => vec![fill(SUN, "M14.4 9.2 A5.2 5.2 0 1 1 4 9.2 A5.2 5.2 0 1 1 14.4 9.2 Z"), fill(CLOUD, FRONT)],
        "cloud-moon" => vec![fill(MOON, "M14.6 10.6 A5.9 5.9 0 1 1 8.2 3.2 A4.8 4.8 0 0 0 14.6 10.6 Z"), fill(CLOUD, FRONT)],
        "rain" => vec![fill(CLOUD, HIGH), line(WATER, "M8.5 17.8 L7.5 20.6 M12.4 17.8 L11.4 20.6 M16.3 17.8 L15.3 20.6")],
        "storm" => vec![fill(SHADE, HIGH), fill(SUN, "M13.2 11.4 L8.9 17 H11.7 L10.4 21.8 L15.4 15.4 H12.5 L14.6 11.4 Z")],
        "snow" => vec![
            fill(CLOUD, HIGH),
            fill(ICE, "M8.6 17 a1.35 1.35 0 1 0 0.01 0 Z M12.2 19.2 a1.35 1.35 0 1 0 0.01 0 Z M15.8 17 a1.35 1.35 0 1 0 0.01 0 Z"),
        ],
        "fog" => vec![
            fill(CLOUD, "M7.4 13 A3.6 3.6 0 0 1 6.9 6.6 A5.4 5.4 0 0 1 17.3 7.4 A3.2 3.2 0 0 1 17.8 13 Z"),
            line(SHADE, "M4 16.4 H20 M7 19.8 H17"),
        ],
        _ => {
            vec![fill(SHADE, "M12.2 13 H19.4 A2.9 2.9 0 0 0 19.8 7.25 A4.4 4.4 0 0 0 11.4 6.7 A3.2 3.2 0 0 0 12.2 13 Z"), fill(CLOUD, LEFT)]
        }
    };
    Shape { paint, ..Default::default() }
}

/// Bateria com o miolo proporcional à carga.
pub fn battery(percent: f64, charging: bool) -> Shape {
    let w = 13.0 * (percent / 100.0).clamp(0.04, 1.0);
    let outline =
        "M4.5 5.5 H18 A1.5 1.5 0 0 1 19.5 7 V17 A1.5 1.5 0 0 1 18 18.5 H4.5 A1.5 1.5 0 0 1 3 17 V7 A1.5 1.5 0 0 1 4.5 5.5 Z M22 10.8 V13.2";
    if charging {
        return shape(outline, "M12.4 8.6 L7.6 12.8 H10.9 L10.1 15.6 L14.9 11.3 H11.6 Z");
    }
    shape(outline, &format!("M4.75 7.25 H{x} V16.75 H4.75 Z", x = 4.75 + w))
}

/// Marca do modo de energia, distinta do raio de carregamento.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BatteryMode {
    #[default]
    Normal,
    Economy,
    Performance,
}

/// A bateria guarda o nível no miolo. Acima dele cabem, sem outro ícone na ilha,
/// o raio (carregando) e a folha (economia) ou as duas setas (desempenho).
pub fn battery_indicator(percent: f64, charging: bool, mode: BatteryMode) -> Shape {
    if !charging && mode == BatteryMode::Normal {
        return battery(percent, false);
    }
    let w = 13.0 * (percent / 100.0).clamp(0.04, 1.0);
    let outline = "M4.5 10 H18 A1.5 1.5 0 0 1 19.5 11.5 V19.5 A1.5 1.5 0 0 1 18 21 H4.5 A1.5 1.5 0 0 1 3 19.5 V11.5 A1.5 1.5 0 0 1 4.5 10 Z M22 14.3 V16.7";
    let mark = match mode {
        BatteryMode::Normal => "",
        BatteryMode::Economy => "M11.5 7.2 C11.5 3.3 15.6 1.3 20.5 1.8 C20.5 6.3 16.4 8.8 11.5 7.2 Z M11.5 7.2 L17 4.5",
        BatteryMode::Performance => "M11.7 5.2 L15.9 1.8 L20.1 5.2 M11.7 8 L15.9 4.6 L20.1 8",
    };
    let bolt = match (charging, mode) {
        (false, _) => "",
        (true, BatteryMode::Normal) => "M13.1 1.3 L8.5 5.3 H11.6 L10.7 8.6 L15.5 4.5 H12.4 Z",
        (true, _) => "M6.1 1.3 L1.5 5.3 H4.6 L3.7 8.6 L8.5 4.5 H5.4 Z",
    };
    shape(&format!("{outline} {mark}"), &format!("M4.75 11.75 H{x} V19.25 H4.75 Z {bolt}", x = 4.75 + w))
}

#[cfg(test)]
mod battery_tests {
    use super::*;

    #[test]
    fn battery_keeps_charge_level_and_distinguishes_modes() {
        let plain = battery_indicator(40.0, false, BatteryMode::Normal);
        let eco = battery_indicator(40.0, false, BatteryMode::Economy);
        let fast = battery_indicator(40.0, false, BatteryMode::Performance);
        let charging = battery_indicator(40.0, true, BatteryMode::Economy);
        assert_eq!(plain.stroke, battery(40.0, false).stroke);
        assert_ne!(eco.stroke, fast.stroke);
        assert_eq!(eco.stroke, charging.stroke);
        assert!(charging.fill.starts_with(&eco.fill));
        for mode in [BatteryMode::Normal, BatteryMode::Economy, BatteryMode::Performance] {
            for charging in [false, true] {
                let shape = battery_indicator(40.0, charging, mode);
                assert_eq!(shape.stroke, shape.stroke.trim());
                assert_eq!(shape.fill, shape.fill.trim());
            }
        }
        assert_ne!(eco.fill, battery_indicator(90.0, false, BatteryMode::Economy).fill);
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Icon {
        pub stroke: RefCell<Option<gsk::Path>>,
        pub fill: RefCell<Option<gsk::Path>>,
        pub faint: RefCell<Option<gsk::Path>>,
        pub paint: RefCell<Vec<(super::Paint, gsk::Path)>>,
        pub size: Cell<i32>,
        pub width: Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Icon {
        const NAME: &'static str = "WindIcon";
        type Type = super::Icon;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Icon {}

    impl WidgetImpl for Icon {
        fn measure(&self, _o: gtk::Orientation, _for: i32) -> (i32, i32, i32, i32) {
            (self.size.get(), self.size.get(), -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let size = self.size.get() as f32;
            let k = size / 24.0;
            let (dx, dy) = ((obj.width() as f32 - size) / 2.0, (obj.height() as f32 - size) / 2.0);
            let color = obj.color();
            s.save();
            s.translate(&graphene::Point::new(dx.round(), dy.round()));
            s.scale(k, k);
            if let Some(p) = &*self.fill.borrow() {
                s.append_fill(p, gsk::FillRule::Winding, &color);
            }
            let st = gsk::Stroke::new(self.width.get());
            st.set_line_cap(gsk::LineCap::Round);
            st.set_line_join(gsk::LineJoin::Round);
            // A cor do texto diz se o fundo é claro.
            let light = color.red() + color.green() + color.blue() < 1.5;
            for (c, path) in &*self.paint.borrow() {
                let rgb = if light { c.light } else { c.dark };
                let part = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.0;
                let ink = gtk::gdk::RGBA::new(part(16), part(8), part(0), color.alpha());
                if c.line {
                    s.append_stroke(path, &st, &ink);
                } else {
                    s.append_fill(path, gsk::FillRule::Winding, &ink);
                }
            }
            if let Some(p) = &*self.faint.borrow() {
                s.append_stroke(p, &st, &color.with_alpha(color.alpha() * 0.28));
            }
            if let Some(p) = &*self.stroke.borrow() {
                s.append_stroke(p, &st, &color);
            }
            s.restore();
        }
    }
}

glib::wrapper! {
    pub struct Icon(ObjectSubclass<imp::Icon>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Icon {
    pub fn new(name: &str, size: i32) -> Self {
        let o: Self = glib::Object::builder()
            .property("can-target", false)
            .property("valign", gtk::Align::Center)
            .property("halign", gtk::Align::Center)
            .build();
        o.imp().size.set(size);
        o.imp().width.set(1.8);
        o.set(name);
        o
    }

    pub fn resize(&self, size: i32) {
        self.imp().size.set(size);
        self.queue_resize();
    }

    pub fn set(&self, name: &str) {
        self.set_shape(&named(name));
    }

    pub fn set_shape(&self, shape: &Shape) {
        let parse = |d: &str| (!d.is_empty()).then(|| gsk::Path::parse(d).ok()).flatten();
        *self.imp().stroke.borrow_mut() = parse(&shape.stroke);
        *self.imp().fill.borrow_mut() = parse(&shape.fill);
        *self.imp().faint.borrow_mut() = parse(&shape.faint);
        *self.imp().paint.borrow_mut() = shape.paint.iter().filter_map(|p| Some((p.clone(), parse(&p.path)?))).collect();
        self.queue_draw();
    }
}

#[cfg(test)]
mod shape_render_tests {
    use super::*;

    #[test]
    fn system_glyphs_parse_with_gsk() {
        let check = |name: &str, s: Shape| {
            for path in [&s.stroke, &s.fill, &s.faint] {
                if !path.is_empty() {
                    assert!(gsk::Path::parse(path).is_ok(), "{name}: {path:?}");
                }
            }
        };
        for name in [
            "wind", "layers", "wifi", "wifi-1", "wifi-2", "wifi-3", "offline", "wired",
            "volume", "volume-low", "volume-mute", "bell", "bell-off", "music", "monitor",
            "keyboard", "leaf", "energy", "up", "down", "battery", "battery-low",
        ] {
            check(name, named(name));
        }
        // A missing optional path must not make GSK drop the battery level.
        for percent in [0.0, 40.0, 100.0] {
            for charging in [false, true] {
                for mode in [BatteryMode::Normal, BatteryMode::Economy, BatteryMode::Performance] {
                    check("dynamic battery", battery_indicator(percent, charging, mode));
                }
            }
        }
    }
}
