#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weather {
    pub temperature: f32,
    pub high: f32,
    pub low: f32,
    pub code: u32,
    pub day: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

// WMO weather interpretation codes as used by Open-Meteo
pub fn describe(code: u32) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, "Clear"),
        1 => (Sky::Clear, "Mostly Clear"),
        2 => (Sky::PartlyCloudy, "Partly Cloudy"),
        3 => (Sky::Cloudy, "Cloudy"),
        45 | 48 => (Sky::Fog, "Fog"),
        51..=57 => (Sky::Rain, "Drizzle"),
        61..=67 | 80..=82 => (Sky::Rain, "Rain"),
        71..=77 | 85 | 86 => (Sky::Snow, "Snow"),
        95..=99 => (Sky::Storm, "Thunderstorm"),
        _ => (Sky::Cloudy, "Cloudy"),
    }
}

pub fn forecast_url(latitude: f64, longitude: f64, fahrenheit: bool) -> String {
    let unit = if fahrenheit { "fahrenheit" } else { "celsius" };
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude:.4}&longitude={longitude:.4}\
         &current=temperature_2m,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto\
         &temperature_unit={unit}"
    )
}

pub fn geocode_url(name: &str) -> String {
    let query: String = name
        .trim()
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            b' ' => "+".to_owned(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://geocoding-api.open-meteo.com/v1/search?name={query}&count=1&format=json")
}

// Scope a key lookup to the object that follows `"section":`
fn section<'a>(json: &'a str, name: &str) -> Option<&'a str> {
    let start = json.find(&format!("\"{name}\":"))?;
    Some(&json[start + name.len() + 3..])
}

fn number(json: &str, key: &str) -> Option<f64> {
    let rest = section(json, key)?.trim_start();
    let rest = rest.strip_prefix('[').unwrap_or(rest);
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '.' | 'e' | 'E' | '+')))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn text(json: &str, key: &str) -> Option<String> {
    let rest = section(json, key)?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

pub fn parse_forecast(json: &str) -> Option<Weather> {
    let current = section(json, "current")?;
    let daily = section(json, "daily")?;
    Some(Weather {
        temperature: number(current, "temperature_2m")? as f32,
        code: number(current, "weather_code")? as u32,
        day: number(current, "is_day").is_none_or(|d| d != 0.0),
        high: number(daily, "temperature_2m_max")? as f32,
        low: number(daily, "temperature_2m_min")? as f32,
    })
}

pub fn parse_place(json: &str) -> Option<Place> {
    let first = section(json, "results")?;
    Some(Place {
        name: text(first, "name")?,
        latitude: number(first, "latitude")?,
        longitude: number(first, "longitude")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORECAST: &str = r#"{"latitude":47.36,"longitude":8.54,"current_units":{"time":"iso8601","temperature_2m":"°C","weather_code":"wmo code","is_day":""},"current":{"time":"2026-12-20T22:00","interval":900,"temperature_2m":-1.4,"weather_code":3,"is_day":0},"daily_units":{"time":"iso8601","temperature_2m_max":"°C","temperature_2m_min":"°C"},"daily":{"time":["2026-12-20"],"temperature_2m_max":[4.2],"temperature_2m_min":[-2.8]}}"#;

    #[test]
    fn parses_open_meteo_forecast() {
        let weather = parse_forecast(FORECAST).unwrap();
        assert_eq!(
            weather,
            Weather {
                temperature: -1.4,
                high: 4.2,
                low: -2.8,
                code: 3,
                day: false,
            }
        );
    }

    #[test]
    fn rejects_error_responses() {
        assert_eq!(parse_forecast(r#"{"error":true,"reason":"bad"}"#), None);
        assert_eq!(parse_place(r#"{"generationtime_ms":0.5}"#), None);
    }

    #[test]
    fn parses_first_geocoding_result() {
        let json = r#"{"results":[{"id":2657896,"name":"Z\u00fcrich","latitude":47.36667,"longitude":8.55,"country":"Switzerland"}]}"#;
        assert_eq!(
            parse_place(json).unwrap(),
            Place {
                name: "Zürich".into(),
                latitude: 47.36667,
                longitude: 8.55,
            }
        );
    }

    #[test]
    fn encodes_city_names() {
        assert_eq!(
            geocode_url("São Paulo"),
            "https://geocoding-api.open-meteo.com/v1/search?name=S%C3%A3o+Paulo&count=1&format=json"
        );
    }

    #[test]
    fn describes_codes() {
        assert_eq!(describe(0).0, Sky::Clear);
        assert_eq!(describe(63).0, Sky::Rain);
        assert_eq!(describe(75).0, Sky::Snow);
        assert_eq!(describe(96).0, Sky::Storm);
    }
}
