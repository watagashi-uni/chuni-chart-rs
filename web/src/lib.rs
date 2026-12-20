// SPDX-License-Identifier: AGPL-3.0-only
use chuni_chart_rs::{
    Result,
    chart::Chart,
    render::{self, Options, Preview},
};
use serde_json::json;
use wasm_bindgen::prelude::*;

fn options(mode: &str, divisions: bool) -> Result<Options> {
    if !matches!(mode, "normal" | "judge" | "early") {
        return Err("Unknown preview mode".into());
    }
    Ok(Options {
        judge: mode == "judge",
        early_attack_only: mode == "early",
        divisions,
        ..Options::default()
    })
}

#[wasm_bindgen]
pub struct Sheet(Preview);

#[wasm_bindgen]
impl Sheet {
    #[wasm_bindgen(constructor)]
    pub fn new(text: &str) -> Result<Sheet> {
        Ok(Sheet(Preview::new(Chart::parse(text)?)?))
    }

    /// Send only the navigation index across the worker boundary.
    pub fn index(&self) -> String {
        let c = &self.0.chart;
        let starts: Vec<_> = self.0.starts().collect();
        let measures: Vec<_> = c
            .measures
            .iter()
            .map(|m| {
                starts
                    .partition_point(|t| *t <= m.time + 1e-7)
                    .saturating_sub(1)
            })
            .collect();
        json!({
            "width": self.0.width(), "height": self.0.height(),
            "starts": starts, "measures": measures,
            "duration": c.duration,
            "bpms": c.tempos.iter().map(|t| t.bpm).collect::<Vec<_>>(),
            "ground": c.notes.iter().filter(|n| n.ground()).count(),
        })
        .to_string()
    }

    pub fn strip(&self, first: usize, end: usize, mode: &str, divisions: bool) -> Result<Vec<u8>> {
        self.0.strip(first..end, &options(mode, divisions)?)
    }

    pub fn png(&self, mode: &str, divisions: bool) -> Result<Vec<u8>> {
        render::render(&self.0.chart, &options(mode, divisions)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DEMO: &str = include_str!("../../tests/fixtures/demo.c2s");

    #[test]
    fn each_mode_uses_the_native_export() {
        let sheet = Sheet::new(DEMO).unwrap();
        let chart = Chart::parse(DEMO).unwrap();
        for mode in ["normal", "judge", "early"] {
            let actual = sheet.png(mode, true).unwrap();
            assert_eq!(
                actual,
                render::render(&chart, &options(mode, true).unwrap()).unwrap()
            );
        }
    }

    #[test]
    fn indexed_strips_include_the_last_partial_measure() {
        let sheet = Sheet::new(DEMO).unwrap();
        let info: serde_json::Value = serde_json::from_str(&sheet.index()).unwrap();
        let columns = info["starts"].as_array().unwrap().len();
        assert!(columns > 1);
        assert_eq!(info["measures"][0], 0);
        assert_eq!(
            *info["measures"].as_array().unwrap().last().unwrap(),
            columns - 1
        );
        for start in 0..columns {
            let tile = sheet.strip(start, start + 1, "normal", true).unwrap();
            assert_eq!(&tile[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(u32::from_be_bytes(tile[16..20].try_into().unwrap()), 248);
            assert_eq!(
                u32::from_be_bytes(tile[20..24].try_into().unwrap()) as f64,
                info["height"].as_f64().unwrap()
            );
        }
        assert_ne!(
            sheet.strip(0, 1, "judge", true).unwrap(),
            sheet.strip(0, 1, "early", true).unwrap()
        );
        assert_ne!(
            sheet.strip(0, 1, "normal", true).unwrap(),
            sheet.strip(0, 1, "normal", false).unwrap()
        );
        assert!(sheet.strip(0, 0, "normal", true).is_err());
        assert!(sheet.strip(0, columns + 1, "normal", true).is_err());
        assert!(sheet.strip(0, 1, "other", true).is_err());
        assert!(Sheet::new("not a chart").is_err());
    }
}
