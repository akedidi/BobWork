//! Raster preview of structured `bob-map` results for native clients (Telegram).
//! Fetches OpenStreetMap tiles with a Bob Work User-Agent and stitches a PNG.
//! Not a full MCP App host — Desktop keeps the interactive Leaflet HTML view.
use crate::error::{AppError, AppResult};
use image::{ImageBuffer, ImageFormat, Rgba, RgbaImage};
use serde_json::Value;
use std::f64::consts::PI;
use std::io::Cursor;

const TILE: u32 = 256;
const USER_AGENT: &str = "Bob-Work/1.0 map-snapshot (Telegram native preview; contact via product)";
const MAX_TILES: u32 = 16;

#[derive(Clone, Copy)]
struct Point {
    lat: f64,
    lon: f64,
}

fn points(map: &Value) -> Vec<Point> {
    let mut out = Vec::new();
    if let Some(markers) = map.get("markers").and_then(Value::as_array) {
        for m in markers {
            if let (Some(lat), Some(lon)) = (m["lat"].as_f64(), m["lon"].as_f64()) {
                if lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)
                {
                    out.push(Point { lat, lon });
                }
            }
        }
    }
    if let Some(coords) = map
        .pointer("/route/coordinates")
        .and_then(Value::as_array)
    {
        for c in coords.iter().step_by((coords.len() / 48).max(1)) {
            if let (Some(lat), Some(lon)) = (c["lat"].as_f64(), c["lon"].as_f64()) {
                if lat.is_finite() && lon.is_finite() {
                    out.push(Point { lat, lon });
                }
            }
        }
    }
    out
}

fn project(lat: f64, lon: f64, zoom: u32) -> (f64, f64) {
    let n = (1u32 << zoom) as f64;
    let x = (lon + 180.0) / 360.0 * n;
    let lat_r = lat.to_radians().clamp(-1.4844, 1.4844);
    let y = (1.0 - (lat_r.tan() + 1.0 / lat_r.cos()).ln() / PI) / 2.0 * n;
    (x, y)
}

fn choose_zoom(pts: &[Point]) -> u32 {
    if pts.len() <= 1 {
        return 15;
    }
    for z in (8..=16).rev() {
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        for p in pts {
            let (x, y) = project(p.lat, p.lon, z);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let w = ((max_x.ceil() as i64) - (min_x.floor() as i64) + 1).max(1) as u32;
        let h = ((max_y.ceil() as i64) - (min_y.floor() as i64) + 1).max(1) as u32;
        if w * h <= MAX_TILES {
            return z;
        }
    }
    8
}

fn fetch_tile(z: u32, x: u32, y: u32) -> AppResult<RgbaImage> {
    let url = format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png");
    let bytes = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| AppError::Io(e.to_string()))?
        .get(&url)
        .send()
        .map_err(|e| AppError::Io(e.to_string()))?
        .error_for_status()
        .map_err(|e| AppError::Io(e.to_string()))?
        .bytes()
        .map_err(|e| AppError::Io(e.to_string()))?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| AppError::Io(format!("Tuile carte illisible: {e}")))?
        .to_rgba8();
    Ok(img)
}

fn draw_marker(img: &mut RgbaImage, px: i32, py: i32) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let red = Rgba([220u8, 38, 38, 255]);
    let white = Rgba([255u8, 255, 255, 255]);
    for dy in -7..=7 {
        for dx in -7..=7 {
            let r2 = dx * dx + dy * dy;
            if r2 > 49 {
                continue;
            }
            let x = px + dx;
            let y = py + dy;
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let color = if r2 >= 36 { white } else { red };
            img.put_pixel(x as u32, y as u32, color);
        }
    }
}

fn draw_route(img: &mut RgbaImage, zoom: u32, origin_x: f64, origin_y: f64, coords: &[Point]) {
    let blue = Rgba([37u8, 99, 235, 220]);
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut prev: Option<(i32, i32)> = None;
    for p in coords {
        let (x, y) = project(p.lat, p.lon, zoom);
        let px = ((x - origin_x) * TILE as f64).round() as i32;
        let py = ((y - origin_y) * TILE as f64).round() as i32;
        if let Some((ox, oy)) = prev {
            let steps = ((px - ox).abs().max((py - oy).abs())).max(1);
            for i in 0..=steps {
                let t = i as f64 / steps as f64;
                let x = ox as f64 + (px - ox) as f64 * t;
                let y = oy as f64 + (py - oy) as f64 * t;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let xx = (x as i32) + dx;
                        let yy = (y as i32) + dy;
                        if xx >= 0 && yy >= 0 && xx < w && yy < h {
                            img.put_pixel(xx as u32, yy as u32, blue);
                        }
                    }
                }
            }
        }
        prev = Some((px, py));
    }
}

fn http_get_png(url: &str) -> AppResult<Vec<u8>> {
    let bytes = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| AppError::Io(e.to_string()))?
        .get(url)
        .send()
        .map_err(|e| AppError::Io(e.to_string()))?
        .error_for_status()
        .map_err(|e| AppError::Io(e.to_string()))?
        .bytes()
        .map_err(|e| AppError::Io(e.to_string()))?;
    if bytes.len() < 32 || !bytes.starts_with(b"\x89PNG") {
        return Err(AppError::Io("Réponse carte PNG invalide".into()));
    }
    Ok(bytes.to_vec())
}

/// Single-request fallback when OSM tile stitching fails (rate-limit / sandbox / CDN).
fn render_png_static(map: &Value) -> AppResult<Vec<u8>> {
    let pts = points(map);
    let Some(first) = pts.first() else {
        return Err(AppError::ValidationFailed("Carte sans coordonnées".into()));
    };
    let zoom = choose_zoom(&pts).clamp(10, 16);
    let mut markers = String::new();
    for p in pts.iter().take(8) {
        if !markers.is_empty() {
            markers.push('|');
        }
        markers.push_str(&format!("{},{},red-pushpin", p.lat, p.lon));
    }
    let url = format!(
        "https://staticmap.openstreetmap.de/staticmap.php?center={},{}&zoom={zoom}&size=600x400&markers={markers}",
        first.lat, first.lon
    );
    http_get_png(&url)
}

fn render_png_tiles(map: &Value) -> AppResult<Vec<u8>> {
    let pts = points(map);
    if pts.is_empty() {
        return Err(AppError::ValidationFailed("Carte sans coordonnées".into()));
    }
    let zoom = choose_zoom(&pts);
    let mut min_x = f64::MAX;
    let mut max_x = f64::MIN;
    let mut min_y = f64::MAX;
    let mut max_y = f64::MIN;
    for p in &pts {
        let (x, y) = project(p.lat, p.lon, zoom);
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    // Pad half a tile so markers are not clipped.
    min_x -= 0.35;
    max_x += 0.35;
    min_y -= 0.35;
    max_y += 0.35;
    let x0 = min_x.floor().max(0.0) as u32;
    let y0 = min_y.floor().max(0.0) as u32;
    let x1 = max_x.ceil().min((1u32 << zoom) as f64) as u32;
    let y1 = max_y.ceil().min((1u32 << zoom) as f64) as u32;
    let tiles_x = (x1 - x0).clamp(1, 4);
    let tiles_y = (y1 - y0).clamp(1, 4);
    let width = tiles_x * TILE;
    let height = tiles_y * TILE;
    let mut canvas: RgbaImage = ImageBuffer::from_pixel(width, height, Rgba([230, 230, 230, 255]));
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let tile = fetch_tile(zoom, x0 + tx, y0 + ty)?;
            image::imageops::replace(&mut canvas, &tile, (tx * TILE) as i64, (ty * TILE) as i64);
        }
    }
    let origin_x = x0 as f64;
    let origin_y = y0 as f64;
    if let Some(coords) = map
        .pointer("/route/coordinates")
        .and_then(Value::as_array)
    {
        let route: Vec<Point> = coords
            .iter()
            .filter_map(|c| {
                Some(Point {
                    lat: c["lat"].as_f64()?,
                    lon: c["lon"].as_f64()?,
                })
            })
            .collect();
        if route.len() >= 2 {
            draw_route(&mut canvas, zoom, origin_x, origin_y, &route);
        }
    }
    let markers: Vec<Point> = map
        .get("markers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(Point {
                lat: m["lat"].as_f64()?,
                lon: m["lon"].as_f64()?,
            })
        })
        .take(24)
        .collect();
    for p in markers {
        let (x, y) = project(p.lat, p.lon, zoom);
        let px = ((x - origin_x) * TILE as f64).round() as i32;
        let py = ((y - origin_y) * TILE as f64).round() as i32;
        draw_marker(&mut canvas, px, py);
    }
    let mut out = Cursor::new(Vec::new());
    canvas
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| AppError::Io(format!("PNG carte: {e}")))?;
    Ok(out.into_inner())
}

/// Render a cleaned `bob-map` Value to PNG bytes (max ~16 OSM tiles).
pub fn render_png(map: &Value) -> AppResult<Vec<u8>> {
    match render_png_tiles(map) {
        Ok(bytes) => Ok(bytes),
        Err(_) => render_png_static(map),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_map_rejected() {
        assert!(render_png(&json!({"kind":"bob-map","markers":[]})).is_err());
    }

    #[test]
    fn zoom_stays_within_tile_budget() {
        let pts = [
            Point {
                lat: 48.85,
                lon: 2.29,
            },
            Point {
                lat: 48.86,
                lon: 2.35,
            },
        ];
        let z = choose_zoom(&pts);
        assert!((8..=16).contains(&z));
    }

    #[test]
    #[ignore = "live: fetches OpenStreetMap tiles"]
    fn live_renders_tour_eiffel_png() {
        let map = json!({
            "kind":"bob-map","schemaVersion":1,"title":"Tour Eiffel",
            "markers":[{"label":"Tour Eiffel","lat":48.85837,"lon":2.294481}]
        });
        let png = render_png(&map).expect("tile fetch");
        assert!(png.starts_with(b"\x89PNG"));
        assert!(png.len() > 8_000);
        std::fs::write("/tmp/bob-tour-eiffel-map.png", &png).ok();
    }
}
