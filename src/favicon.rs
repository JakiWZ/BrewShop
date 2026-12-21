//! Package icons: the favicon of each package's homepage, fetched on demand and cached on disk.
use crate::catalog::cache_dir;
use eframe::egui::ColorImage;

/// Host of an http(s) homepage, only if it is a plain hostname (it ends up in a URL and a file name).
pub fn domain(homepage: &str) -> Option<String> {
    let rest = homepage.split("://").nth(1)?;
    let host = rest.split(['/', '?', '#']).next()?.split(':').next()?.to_lowercase();
    (host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')).then_some(host)
}

/// Cached or freshly downloaded icon. `None`: offline, or the bytes were not an image (the latter is remembered).
pub fn fetch(domain: &str) -> Option<ColorImage> {
    let path = cache_dir().join("icons").join(format!("{domain}.png"));
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            // ponytail: third-party favicon service (it sees the hostnames); direct /favicon.ico needs ICO decoding
            // 404 when the site has no icon (instead of a generic globe): remembered as an empty file
            let url = format!("https://t3.gstatic.com/faviconV2?client=SOCIAL&type=FAVICON&fallback_opts=TYPE,SIZE,URL&url=https://{domain}&size=64");
            // a hung connection must not hold one of the few icon slots forever
            let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(10))).build().into();
            let b = match agent.get(&url).call() {
                Ok(r) => r.into_body().with_config().limit(1 << 20).read_to_vec().ok()?,
                Err(ureq::Error::StatusCode(404)) => vec![],
                Err(_) => return None,
            };
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&path, if image::load_from_memory(&b).is_ok() { &b[..] } else { &[] });
            b
        }
    };
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::domain;

    #[test]
    fn only_plain_hostnames_are_accepted() {
        assert_eq!(domain("https://Www.Example.com:8080/a?b").as_deref(), Some("www.example.com"));
        assert_eq!(domain("https://localhost/"), None);
        assert_eq!(domain("https://a.com/../x").as_deref(), Some("a.com"));
        assert_eq!(domain("https://evil.com&x=1/"), None);
        assert_eq!(domain("nonsense"), None);
    }
}
