use crate::model::*;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Paths {
    pub dir: PathBuf,
}
impl Paths {
    pub fn new() -> Self {
        let dir = std::env::var_os("KEYLOOM_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let exe = std::env::current_exe().unwrap_or_default();
                let parent = exe.parent().unwrap_or(Path::new("."));
                if parent.ends_with("debug") || parent.ends_with("release") {
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data")
                } else {
                    parent.join("data")
                }
            });
        Self { dir }
    }
    pub fn config(&self) -> PathBuf {
        self.dir.join("config.json")
    }
    pub fn stats(&self) -> PathBuf {
        self.dir.join("stats.json")
    }
    pub fn load(&self) -> (Config, Stats, String) {
        let mut notice = String::new();
        let mut config = Config::default();
        if self.config().exists() || self.config().with_extension("json.bak").exists() {
            match read_recover::<Config>(&self.config()) {
                Ok((mut c, backup)) => match c.validate() {
                    Ok(()) => {
                        config = c;
                        if backup {
                            notice = "主配置损坏，已恢复上次保存的备份。".into();
                        }
                    }
                    Err(e) => {
                        notice = format!("配置未加载：{e}。原文件已保留；当前使用默认配置。");
                    }
                },
                Err(e) => {
                    notice = format!("配置读取失败：{e}。原文件已保留；当前使用默认配置。");
                }
            }
        } else if let Some(legacy) = self.legacy_path() {
            match import_config(&legacy) {
                Ok(c) => {
                    config = c;
                    match self.save_config(&config) {
                        Ok(()) => notice = "已迁移旧版布局与按键配置，原文件保留。".into(),
                        Err(e) => notice = format!("已读取旧配置，但保存失败：{e}"),
                    }
                }
                Err(e) => notice = format!("旧配置迁移失败：{e}"),
            }
        }
        let stats = match read_recover::<Stats>(&self.stats()) {
            Ok((s, _)) => s,
            Err(_) if !self.stats().exists() => {
                let imported = self
                    .legacy_path()
                    .and_then(|p| read_json::<Stats>(&p.with_file_name("stats.json")).ok())
                    .unwrap_or_default();
                if imported.total > 0
                    && let Err(e) = self.save_stats(&imported)
                {
                    notice.push_str(&format!(" 统计保存失败：{e}"));
                }
                imported
            }
            Err(e) => {
                notice.push_str(&format!(" 统计读取失败：{e}；原文件保留。"));
                Stats::default()
            }
        };
        (config, stats, notice)
    }
    pub fn save_config(&self, config: &Config) -> Result<(), String> {
        write_json(&self.config(), config)
    }
    pub fn save_stats(&self, stats: &Stats) -> Result<(), String> {
        write_json(&self.stats(), stats)
    }
    fn legacy_path(&self) -> Option<PathBuf> {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let exe = std::env::current_exe().ok()?;
        let candidates = [
            manifest.join("../Keyboard-Overlay-main/config.json"),
            exe.parent()?
                .join("../../Keyboard-Overlay-main/config.json"),
            exe.parent()?.join("../Keyboard-Overlay-main/config.json"),
        ];
        candidates.into_iter().find(|p| p.is_file())
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}
fn read_recover<T: DeserializeOwned>(path: &Path) -> Result<(T, bool), String> {
    match read_json(path) {
        Ok(v) => Ok((v, false)),
        Err(e) => read_json(&path.with_extension("json.bak"))
            .map(|v| (v, true))
            .map_err(|_| e),
    }
}
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    // Never replace a good backup with a corrupt primary file.
    if path.exists() && read_json::<serde_json::Value>(path).is_ok() {
        fs::copy(path, path.with_extension("json.bak")).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn import_config(path: &Path) -> Result<Config, String> {
    let value: serde_json::Value = read_json(path)?;
    let mut config = if value.get("groups").is_some() {
        migrate_legacy(&value)?
    } else {
        serde_json::from_value(value).map_err(|e| e.to_string())?
    };
    config.validate()?;
    Ok(config)
}
fn migrate_legacy(v: &serde_json::Value) -> Result<Config, String> {
    let mut c = Config::default();
    c.tracks.clear();
    c.appearance.scale = v["scale"].as_f64().unwrap_or(1.0) as f32;
    c.appearance.key_size = 48.0;
    c.appearance.gap = 8.0;
    let ah = &v["autoHide"];
    c.appearance.auto_hide = ah["enabled"].as_bool().unwrap_or(false);
    c.appearance.compact = ah["compact"].as_bool().unwrap_or(false);
    c.appearance.session_count = ah["sessionCount"].as_bool().unwrap_or(false);
    c.appearance.idle_seconds = 30.0;
    c.appearance.compact_align = match ah["compactDir"].as_str() {
        Some("start" | "left" | "top") => CompactAlign::Start,
        Some("end" | "right" | "bottom") => CompactAlign::End,
        _ => CompactAlign::Center,
    };
    let groups = v["groups"].as_object().ok_or("旧配置 groups 格式不正确")?;
    for (index, (_, g)) in groups.iter().enumerate() {
        let mut track = Track {
            id: index as u64 + 1,
            name: g["name"].as_str().unwrap_or("导入的轨道").into(),
            enabled: g["enabled"].as_bool().unwrap_or(true),
            x: g["x"].as_f64().unwrap_or(50.0) as f32,
            y: g["y"].as_f64().unwrap_or(75.0) as f32,
            direction: serde_json::from_value(g["direction"].clone()).unwrap_or_default(),
            keys: vec![],
        };
        if let Some(keys) = g["keys"].as_array() {
            for k in keys {
                let raw = k["key"].as_str().unwrap_or("");
                let key = normalize_key(raw)
                    .ok_or_else(|| format!("旧版按键 {raw} 无法识别，请在旧配置中更正后导入"))?;
                let color = k["color"]
                    .as_str()
                    .and_then(parse_color)
                    .unwrap_or([85, 222, 195]);
                track.keys.push(Binding {
                    key,
                    color,
                    auto_hide: k["autoHide"].as_bool().unwrap_or(true),
                    hide_motion: serde_json::from_value(k["hideAnim"].clone()).unwrap_or_default(),
                    show_motion: serde_json::from_value(k["showAnim"].clone()).unwrap_or_default(),
                    ..Binding::default()
                });
            }
        }
        c.tracks.push(track);
    }
    Ok(c)
}
fn parse_color(raw: &str) -> Option<[u8; 3]> {
    let v = raw.trim_start_matches('#');
    if v.len() != 6 || !v.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&v[0..2], 16).ok()?,
        u8::from_str_radix(&v[2..4], 16).ok()?,
        u8::from_str_radix(&v[4..6], 16).ok()?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_legacy_config_migrates_all_tracks() {
        let raw = include_str!("../tests/fixtures/legacy-config.json");
        let old: serde_json::Value = serde_json::from_str(raw).unwrap();
        let mut c = migrate_legacy(&old).unwrap();
        c.validate().unwrap();
        assert_eq!(c.tracks.len(), old["groups"].as_object().unwrap().len());
        assert_eq!(c.keys().count(), 12);
        assert_eq!(c.appearance.scale, 1.7);
        assert!(c.appearance.auto_hide && c.appearance.compact);
    }
    #[test]
    fn atomic_save_replaces_existing_and_recovers_backup() {
        let dir = std::env::temp_dir().join(format!("keyloom-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let a = Config::default();
        let mut b = a.clone();
        b.appearance.scale = 2.0;
        write_json(&path, &a).unwrap();
        write_json(&path, &b).unwrap();
        assert_eq!(read_json::<Config>(&path).unwrap().appearance.scale, 2.0);
        fs::write(&path, "{broken").unwrap();
        let (recovered, backup) = read_recover::<Config>(&path).unwrap();
        assert!(backup);
        assert_eq!(recovered, a);
        fs::remove_file(path).unwrap();
        fs::remove_file(dir.join("config.json.bak")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
