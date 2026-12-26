//! Patch Bay form data and the editor's one-shot simulation. Only cables are saved.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wallpaper_studio_svg::color::{hex_rgba, mix};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cpu,
    Ram,
    Gpu,
    Battery,
    Upload,
    Download,
    Temperature,
    Daylight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BatteryState {
    OnBattery,
    Plugged,
    NoBattery,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cable {
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<[f64; 2]>,
    pub map: Mapping,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<BatteryState, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mapping {
    Range { out: [f64; 2] },
    ColorRamp { stops: Vec<Stop<String>> },
    Threshold { stops: Vec<Stop<Value>> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop<T> {
    pub at: f64,
    pub value: T,
}

#[derive(Default, Debug)]
pub struct Samples {
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    pub gpu: Option<f64>,
    pub battery_charge: Option<f64>,
    pub battery_state: Option<BatteryState>,
    pub upload: Option<f64>,
    pub download: Option<f64>,
    pub temperature: Option<f64>,
    pub daylight: Option<f64>,
}

impl Samples {
    pub fn reading(&self, source: Source) -> Option<f64> {
        match source {
            Source::Cpu => self.cpu,
            Source::Ram => self.ram,
            Source::Gpu => self.gpu,
            Source::Battery if self.battery_state == Some(BatteryState::NoBattery) => None,
            Source::Battery => self.battery_charge,
            Source::Upload => self.upload,
            Source::Download => self.download,
            Source::Temperature => self.temperature,
            Source::Daylight => self.daylight,
        }
    }
}

impl Cable {
    pub fn input_bounds(&self) -> Result<[f64; 2], String> {
        match self.source {
            Source::Temperature | Source::Upload | Source::Download => self
                .bounds
                .filter(|[lo, hi]| lo.is_finite() && hi.is_finite() && lo < hi)
                .ok_or_else(|| "expected finite input bounds with min < max".into()),
            _ => match self.bounds {
                None | Some([0., 100.]) => Ok([0., 100.]),
                _ => Err("percentage sources have fixed 0–100 bounds".into()),
            },
        }
    }

    /// The target schema has already checked output types, colors and stop order.
    pub(crate) fn preview(
        &self,
        samples: &Samples,
        integral: bool,
    ) -> Result<Option<Value>, String> {
        let bounds = self.input_bounds()?;
        if self.source == Source::Battery {
            if let Some(value) = samples.battery_state.and_then(|s| self.overrides.get(&s)) {
                return Ok(Some(value.clone()));
            }
        } else if !self.overrides.is_empty() {
            return Err("only battery cables can override by state".into());
        }
        let Some(x) = samples.reading(self.source) else {
            return Ok(None);
        };
        if !x.is_finite() {
            return Err("expected a finite reading".into());
        }
        let value = match &self.map {
            Mapping::Range { out } => {
                let n = interpolate(x, bounds, *out);
                if integral {
                    json!(n.round() as i64)
                } else {
                    json!(n)
                }
            }
            Mapping::Threshold { stops } => {
                let t = interpolate(x, bounds, [0., 1.]);
                stops[stops.partition_point(|s| s.at <= t) - 1]
                    .value
                    .clone()
            }
            Mapping::ColorRamp { stops } => {
                let t = interpolate(x, bounds, [0., 1.]);
                let i = stops
                    .partition_point(|s| s.at <= t)
                    .clamp(1, stops.len() - 1);
                let (a, b) = (&stops[i - 1], &stops[i]);
                let u = interpolate(t, [a.at, b.at], [0., 1.]);
                let (left, alpha) = hex_rgba(&a.value)?;
                let (right, beta) = hex_rgba(&b.value)?;
                let mut color = mix(&left, &right, u);
                if a.value.len() == 9 || b.value.len() == 9 {
                    let opacity = ((alpha + (beta - alpha) * u) * 255.).round_ties_even() as u8;
                    color.push_str(&format!("{opacity:02x}"));
                }
                Value::String(color)
            }
        };
        Ok(Some(value))
    }
}

fn interpolate(x: f64, [lo, hi]: [f64; 2], [start, end]: [f64; 2]) -> f64 {
    if x <= lo {
        return start;
    }
    if x >= hi {
        return end;
    }
    // Multiply before dividing so e.g. 58% of 25 is exactly 14.5. Scale
    // extreme finite bounds only when the span or product would overflow.
    let span = hi - lo;
    let product = (x - lo) * (end - start);
    if product.is_finite() && span.is_finite() {
        start + product / span
    } else {
        let t = (x / 2. - lo / 2.) / (hi / 2. - lo / 2.);
        start + t * (end - start)
    }
}
