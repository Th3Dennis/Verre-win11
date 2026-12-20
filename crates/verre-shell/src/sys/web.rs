use windows::core::{Result, HSTRING};
use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;

pub fn http_get(url: &str) -> Result<String> {
    let client = HttpClient::new()?;
    let body = client
        .GetStringAsync(&Uri::CreateUri(&HSTRING::from(url))?)?
        .join()?;
    Ok(body.to_string_lossy())
}
