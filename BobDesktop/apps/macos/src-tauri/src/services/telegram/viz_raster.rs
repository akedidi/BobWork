//! Rasterize visualize HTML/SVG artifacts to PNG for Telegram inline photos.
//!
//! Telegram cannot run ECharts/canvas in a message bubble. We screenshot the
//! durable local file with headless Chrome (already common on Bob Desktop Macs),
//! then fall back to Quick Look (`qlmanage`) when Chrome is unavailable.

use crate::error::{AppError, AppResult};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const CHROME_CANDIDATES: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
];

/// Prefer installed Chrome/Chromium/Edge for JS charts (ECharts needs a real engine).
pub(in crate::services::telegram) fn chrome_binary() -> Option<PathBuf> {
    CHROME_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

fn file_url(path: &Path) -> AppResult<String> {
    let url = url::Url::from_file_path(path).map_err(|_| {
        AppError::ValidationFailed("Chemin de visualisation invalide pour le rendu.".into())
    })?;
    Ok(url.to_string())
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 64
}

fn wait_for_png(path: &Path, timeout: Duration) -> Option<Vec<u8>> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(bytes) = fs::read(path) {
            if is_png(&bytes) {
                return Some(bytes);
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    fs::read(path).ok().filter(|bytes| is_png(bytes))
}

fn rasterize_with_chrome(source: &Path, out_png: &Path) -> AppResult<Vec<u8>> {
    let chrome = chrome_binary().ok_or_else(|| {
        AppError::Io("Aucun navigateur Chrome/Chromium/Edge pour rasteriser la visualisation.".into())
    })?;
    let url = file_url(source)?;
    let _ = fs::remove_file(out_png);
    let status = Command::new(&chrome)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--no-first-run",
            "--no-default-browser-check",
            "--virtual-time-budget=10000",
            "--run-all-compositor-stages-before-draw",
            "--window-size=720,520",
            &format!("--screenshot={}", out_png.display()),
            &url,
        ])
        .output()
        .map_err(|_| AppError::Io("Échec du lancement du navigateur headless.".into()))?;
    if !status.status.success() && !out_png.is_file() {
        return Err(AppError::Io(
            "Le navigateur headless n’a pas produit d’aperçu PNG.".into(),
        ));
    }
    wait_for_png(out_png, Duration::from_secs(8)).ok_or_else(|| {
        AppError::Io("Aperçu PNG introuvable après le rendu headless.".into())
    })
}

fn rasterize_with_qlmanage(source: &Path, out_dir: &Path) -> AppResult<Vec<u8>> {
    let status = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", "1400", "-o"])
        .arg(out_dir)
        .arg(source)
        .output()
        .map_err(|_| AppError::Io("Quick Look (qlmanage) indisponible.".into()))?;
    if !status.status.success() {
        return Err(AppError::Io(
            "Quick Look n’a pas pu prévisualiser la visualisation.".into(),
        ));
    }
    let stem = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("preview");
    let expected = out_dir.join(format!("{stem}.png"));
    if let Ok(bytes) = fs::read(&expected) {
        if is_png(&bytes) {
            return Ok(bytes);
        }
    }
    // qlmanage sometimes suffixes oddly; pick the newest PNG in the dir.
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = fs::read_dir(out_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
                    if newest
                        .as_ref()
                        .map(|(t, _)| modified > *t)
                        .unwrap_or(true)
                    {
                        newest = Some((modified, path));
                    }
                }
            }
        }
    }
    newest
        .and_then(|(_, path)| fs::read(path).ok())
        .filter(|bytes| is_png(bytes))
        .ok_or_else(|| AppError::Io("Aucune vignette PNG Quick Look.".into()))
}

/// Render a local HTML/SVG visualize file to PNG bytes suitable for `sendPhoto`.
pub(in crate::services::telegram) fn rasterize_visualize_file(source: &Path) -> AppResult<Vec<u8>> {
    if !source.is_file() {
        return Err(AppError::ValidationFailed(
            "Fichier de visualisation introuvable.".into(),
        ));
    }
    let dir = tempfile::tempdir()
        .map_err(|_| AppError::Io("Impossible de créer un dossier temporaire.".into()))?;
    let out_png = dir.path().join("telegram-viz.png");
    match rasterize_with_chrome(source, &out_png) {
        Ok(bytes) if bytes.len() < 9 * 1024 * 1024 => Ok(bytes),
        Ok(_) => Err(AppError::ValidationFailed(
            "Aperçu PNG trop volumineux pour Telegram.".into(),
        )),
        Err(chrome_err) => match rasterize_with_qlmanage(source, dir.path()) {
            Ok(bytes) if bytes.len() < 9 * 1024 * 1024 => Ok(bytes),
            Ok(_) => Err(AppError::ValidationFailed(
                "Aperçu PNG trop volumineux pour Telegram.".into(),
            )),
            Err(_) => Err(chrome_err),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_png_magic() {
        let mut ok = b"\x89PNG\r\n\x1a\n".to_vec();
        ok.extend(std::iter::repeat_n(0u8, 80));
        assert!(is_png(&ok));
        assert!(!is_png(b"<html>"));
        assert!(!is_png(b"\x89PNG\r\n\x1a\nshort"));
    }

    #[test]
    fn file_url_encodes_spaces() {
        let path = Path::new("/tmp/Application Support/chart.html");
        let url = file_url(path).unwrap();
        assert!(url.starts_with("file://"));
        assert!(url.contains("Application%20Support") || url.contains("Application Support"));
    }
}
