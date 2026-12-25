//! The offline tile store: one SQLite file per saved map area, plus a size-capped cache of
//! tiles seen while browsing online. Also elevation from terrain-RGB tiles.

use crate::geo::{lat_to_y, lon_to_x, TPt};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

/// Vector map tiles (OpenMapTiles schema, as served, usually gzip-compressed).
pub const VECTOR: i64 = 0;
/// Terrain tiles (Terrarium PNG: height = R*256 + G + B/256 - 32768).
pub const DEM: i64 = 1;

pub struct TileDb {
    conn: Connection,
    pub path: PathBuf,
}

impl TileDb {
    pub fn open(path: &Path) -> Result<TileDb, String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS tiles (layer INTEGER NOT NULL, z INTEGER NOT NULL, x INTEGER NOT NULL, y INTEGER NOT NULL,
               data BLOB NOT NULL, at INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (layer, z, x, y)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        Ok(TileDb { conn, path: path.to_path_buf() })
    }

    pub fn get(&self, layer: i64, z: u8, x: u32, y: u32) -> Option<Vec<u8>> {
        self.conn
            .query_row("SELECT data FROM tiles WHERE layer=?1 AND z=?2 AND x=?3 AND y=?4", params![layer, z, x, y], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn has(&self, layer: i64, z: u8, x: u32, y: u32) -> bool {
        self.conn
            .query_row("SELECT 1 FROM tiles WHERE layer=?1 AND z=?2 AND x=?3 AND y=?4", params![layer, z, x, y], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn put(&self, layer: i64, z: u8, x: u32, y: u32, data: &[u8], at: i64) -> Result<(), String> {
        self.conn
            .execute("INSERT OR REPLACE INTO tiles (layer, z, x, y, data, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![layer, z, x, y, data, at])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Marks a cached tile as used (for trimming the oldest first).
    pub fn touch(&self, layer: i64, z: u8, x: u32, y: u32, at: i64) {
        let _ = self.conn.execute("UPDATE tiles SET at=?5 WHERE layer=?1 AND z=?2 AND x=?3 AND y=?4 AND at < ?5 - 3600000", params![layer, z, x, y, at]);
    }

    pub fn begin(&self) {
        let _ = self.conn.execute_batch("BEGIN");
    }
    pub fn commit(&self) {
        let _ = self.conn.execute_batch("COMMIT");
    }

    /// (tile count, bytes)
    pub fn size(&self) -> (u64, u64) {
        self.conn
            .query_row("SELECT COUNT(*), COALESCE(SUM(LENGTH(data)),0) FROM tiles", [], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)))
            .unwrap_or((0, 0))
    }

    /// Deletes the least recently used tiles until the store is under `max_bytes`.
    pub fn trim(&self, max_bytes: u64) -> u64 {
        let (_, bytes) = self.size();
        if bytes <= max_bytes {
            return 0;
        }
        let mut excess = (bytes - max_bytes) as i64 + (max_bytes as i64 / 10);
        let mut victims: Vec<(i64, u8, u32, u32)> = Vec::new();
        if let Ok(mut st) = self.conn.prepare("SELECT layer, z, x, y, LENGTH(data) FROM tiles ORDER BY at ASC") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u8>(1)?, r.get::<_, u32>(2)?, r.get::<_, u32>(3)?, r.get::<_, i64>(4)?))) {
                for row in rows.flatten() {
                    if excess <= 0 {
                        break;
                    }
                    excess -= row.4;
                    victims.push((row.0, row.1, row.2, row.3));
                }
            }
        }
        self.begin();
        for (l, z, x, y) in &victims {
            let _ = self.conn.execute("DELETE FROM tiles WHERE layer=?1 AND z=?2 AND x=?3 AND y=?4", params![l, z, x, y]);
        }
        self.commit();
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
        victims.len() as u64
    }

    pub fn meta(&self, k: &str) -> Option<String> {
        self.conn.query_row("SELECT v FROM meta WHERE k=?1", params![k], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn set_meta(&self, k: &str, v: &str) {
        let _ = self.conn.execute("INSERT OR REPLACE INTO meta (k, v) VALUES (?1, ?2)", params![k, v]);
    }
}

/// A decoded Terrarium terrain tile: heights in metres, row by row.
pub struct DemTile {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

impl DemTile {
    pub fn decode(png_bytes: &[u8]) -> Option<DemTile> {
        let dec = png::Decoder::new(std::io::Cursor::new(png_bytes));
        let mut reader = dec.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        let ch = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            _ => return None,
        };
        if info.bit_depth != png::BitDepth::Eight {
            return None;
        }
        let (w, h) = (info.width as usize, info.height as usize);
        let data = (0..w * h)
            .map(|i| {
                let j = i * ch;
                (buf[j] as f32 * 256.0 + buf[j + 1] as f32 + buf[j + 2] as f32 / 256.0) - 32768.0
            })
            .collect();
        Some(DemTile { w, h, data })
    }

    /// Height at a place inside tile (z, x, y), bilinear between pixels.
    pub fn sample(&self, z: u8, x: u32, y: u32, p: &TPt) -> Option<f64> {
        let n = (1u64 << z) as f64;
        let fx = ((p.lon + 180.0) / 360.0 * n - x as f64) * self.w as f64 - 0.5;
        let r = p.lat.clamp(-85.05, 85.05).to_radians();
        let fy = ((1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * n - y as f64) * self.h as f64 - 0.5;
        let at = |px: isize, py: isize| -> f64 {
            let px = px.clamp(0, self.w as isize - 1) as usize;
            let py = py.clamp(0, self.h as isize - 1) as usize;
            self.data[py * self.w + px] as f64
        };
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
        let bot = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
        let v = top * (1.0 - ty) + bot * ty;
        if (-500.0..=9000.0).contains(&v) { Some(v) } else { None }
    }
}

/// Height in metres at a place from a Terrarium PNG tile.
pub fn dem_height(png_bytes: &[u8], z: u8, x: u32, y: u32, p: &TPt) -> Option<f64> {
    DemTile::decode(png_bytes)?.sample(z, x, y, p)
}

/// The terrain tile (z, x, y) that holds a place.
pub fn dem_tile_for(p: &TPt, z: u8) -> (u8, u32, u32) {
    (z, lon_to_x(p.lon, z), lat_to_y(p.lat, z))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terrarium_png(h: f64) -> Vec<u8> {
        let v = h + 32768.0;
        let (r, g, b) = ((v / 256.0).floor() as u8, (v % 256.0).floor() as u8, ((v.fract()) * 256.0) as u8);
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, 4, 4);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            let px: Vec<u8> = (0..16).flat_map(|_| [r, g, b]).collect();
            w.write_image_data(&px).unwrap();
        }
        out
    }

    #[test]
    fn store_and_heights() {
        let dir = std::env::temp_dir().join(format!("tk-tiles-{}", std::process::id()));
        let db = TileDb::open(&dir.join("a.db")).unwrap();
        db.put(VECTOR, 14, 1, 2, b"abc", 10).unwrap();
        db.put(VECTOR, 14, 1, 3, &[0u8; 1000], 5).unwrap();
        db.put(DEM, 12, 1, 2, b"png", 20).unwrap();
        assert_eq!(db.get(VECTOR, 14, 1, 2).as_deref(), Some(&b"abc"[..]));
        assert!(db.has(DEM, 12, 1, 2) && !db.has(DEM, 12, 1, 3));
        assert_eq!(db.size(), (3, 1006));
        // the oldest (the 1000-byte tile) goes first
        assert_eq!(db.trim(500), 1);
        assert!(db.get(VECTOR, 14, 1, 3).is_none() && db.get(VECTOR, 14, 1, 2).is_some());
        db.set_meta("version", "x");
        assert_eq!(db.meta("version").as_deref(), Some("x"));
        let png = terrarium_png(1234.0);
        let p = TPt::new(54.45, -3.0);
        let (z, x, y) = dem_tile_for(&p, 12);
        let hgt = dem_height(&png, z, x, y, &p).unwrap();
        assert!((hgt - 1234.0).abs() < 0.01, "{hgt}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
