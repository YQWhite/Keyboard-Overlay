use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Left,
    Right,
    Down,
    #[default]
    Up,
}
impl Direction {
    pub const ALL: [Self; 4] = [Self::Up, Self::Down, Self::Left, Self::Right];
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "向上",
            Self::Down => "向下",
            Self::Left => "向左",
            Self::Right => "向右",
        }
    }
    pub fn vertical_stack(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Fade,
    Up,
    Down,
    Left,
    Right,
}
impl Motion {
    pub const ALL: [Self; 5] = [Self::Fade, Self::Up, Self::Down, Self::Left, Self::Right];
    pub fn label(self) -> &'static str {
        match self {
            Self::Fade => "淡入淡出",
            Self::Up => "上方滑动",
            Self::Down => "下方滑动",
            Self::Left => "左侧滑动",
            Self::Right => "右侧滑动",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompactAlign {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub key: String,
    pub label: String,
    pub color: [u8; 3],
    pub auto_hide: bool,
    pub show_motion: Motion,
    pub hide_motion: Motion,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            key: "W".into(),
            label: String::new(),
            color: [85, 222, 195],
            auto_hide: true,
            show_motion: Motion::Fade,
            hide_motion: Motion::Fade,
        }
    }
}
impl Binding {
    pub fn new(key: &str, color: [u8; 3]) -> Self {
        Self {
            key: key.into(),
            color,
            ..Self::default()
        }
    }
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            &self.key
        } else {
            &self.label
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub x: f32,
    pub y: f32,
    pub direction: Direction,
    pub keys: Vec<Binding>,
}
impl Default for Track {
    fn default() -> Self {
        Self {
            id: 1,
            name: "新轨道".into(),
            enabled: true,
            x: 50.0,
            y: 78.0,
            direction: Direction::Up,
            keys: vec![Binding::default()],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub scale: f32,
    pub key_size: f32,
    pub gap: f32,
    pub radius: f32,
    pub opacity: f32,
    pub trail_length: f32,
    pub trail_speed: f32,
    pub show_counts: bool,
    pub show_kps: bool,
    pub auto_hide: bool,
    pub idle_seconds: f64,
    pub compact: bool,
    pub compact_align: CompactAlign,
    pub session_count: bool,
    pub animations: bool,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            scale: 1.3,
            key_size: 52.0,
            gap: 10.0,
            radius: 10.0,
            opacity: 0.86,
            trail_length: 240.0,
            trail_speed: 240.0,
            show_counts: true,
            show_kps: true,
            auto_hide: false,
            idle_seconds: 8.0,
            compact: false,
            compact_align: CompactAlign::Center,
            session_count: false,
            animations: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub desktop: bool,
    pub obs: bool,
    pub monitor: usize,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub fps: u32,
    pub unlimited_fps: bool,
    pub obs_host: String,
    pub obs_port: u16,
    pub obs_scene: String,
    pub close_to_tray: bool,
    pub start_hidden: bool,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            desktop: true,
            obs: false,
            monitor: 0,
            canvas_width: 1920,
            canvas_height: 1080,
            fps: 60,
            unlimited_fps: false,
            obs_host: "127.0.0.1".into(),
            obs_port: 4455,
            obs_scene: String::new(),
            close_to_tray: true,
            start_hidden: false,
        }
    }
}

impl Output {
    /// Zero denotes uncapped rendering; preserve the slider value for toggling back.
    pub fn frame_limit(&self, refresh_hz: u32) -> u32 {
        if self.unlimited_fps {
            0
        } else {
            self.fps.clamp(1, refresh_hz.max(1))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub tracks: Vec<Track>,
    pub appearance: Appearance,
    pub output: Output,
}
impl Default for Config {
    fn default() -> Self {
        let mut left = Track {
            name: "移动 / WASD".into(),
            id: 1,
            x: 9.0,
            y: 72.0,
            direction: Direction::Right,
            ..Track::default()
        };
        left.keys = ["W", "A", "S", "D"]
            .iter()
            .map(|k| Binding::new(k, [85, 222, 195]))
            .collect();
        let mut right = Track {
            name: "技能 / ACTION".into(),
            id: 2,
            x: 78.0,
            y: 85.0,
            ..Track::default()
        };
        right.keys = ["Q", "E", "SPACE", "LMB"]
            .iter()
            .map(|k| Binding::new(k, [165, 144, 255]))
            .collect();
        Self {
            version: 1,
            tracks: vec![left, right],
            appearance: Appearance::default(),
            output: Output::default(),
        }
    }
}
impl Config {
    pub fn next_id(&self) -> u64 {
        self.tracks
            .iter()
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.tracks
            .iter()
            .flat_map(|t| t.keys.iter().map(|b| b.key.as_str()))
    }
    pub fn validate(&mut self) -> Result<(), String> {
        if self.version > 1 {
            return Err("配置来自较新版本，无法覆盖。请使用相应版本或选择另一份配置。".into());
        }
        if self.tracks.len() > 64 {
            return Err("最多支持 64 条轨道".into());
        }
        let mut ids = std::collections::HashSet::new();
        for t in &mut self.tracks {
            if !ids.insert(t.id) {
                return Err("配置包含重复轨道 ID".into());
            }
            if !t.x.is_finite() || !t.y.is_finite() {
                return Err("轨道坐标不是有效数字".into());
            }
            t.x = t.x.clamp(0.0, 100.0);
            t.y = t.y.clamp(0.0, 100.0);
            if t.keys.len() > 64 {
                return Err("每条轨道最多支持 64 个按键".into());
            }
            for b in &mut t.keys {
                b.key = normalize_key(&b.key).ok_or_else(|| format!("不支持的按键：{}", b.key))?;
            }
        }
        self.output.canvas_width = self.output.canvas_width.clamp(320, 7680);
        self.output.canvas_height = self.output.canvas_height.clamp(240, 4320);
        self.output.fps = self.output.fps.max(1);
        let a = &mut self.appearance;
        for (v, low, high) in [
            (&mut a.scale, 0.4, 3.0),
            (&mut a.key_size, 28.0, 96.0),
            (&mut a.gap, 0.0, 32.0),
            (&mut a.radius, 0.0, 30.0),
            (&mut a.opacity, 0.1, 1.0),
            (&mut a.trail_length, 0.0, 600.0),
            (&mut a.trail_speed, 60.0, 800.0),
        ] {
            if !v.is_finite() {
                return Err("外观配置包含无效数字".into());
            }
            *v = v.clamp(low, high);
        }
        if !a.idle_seconds.is_finite() {
            return Err("隐藏延迟不是有效数字".into());
        }
        a.idle_seconds = a.idle_seconds.clamp(0.5, 120.0);
        Ok(())
    }
}

pub fn normalize_key(s: &str) -> Option<String> {
    let key = s.trim().to_uppercase();
    let alias = match key.as_str() {
        " " | "SPACEBAR" => "SPACE",
        "ESCAPE" => "ESC",
        "RETURN" => "ENTER",
        "CONTROL" | "LEFT CTRL" | "RIGHT CTRL" | "LCTRL" | "RCTRL" => "CTRL",
        "LEFT SHIFT" | "RIGHT SHIFT" | "LSHIFT" | "RSHIFT" => "SHIFT",
        "LEFT ALT" | "RIGHT ALT" | "ALT GR" | "LALT" | "RALT" => "ALT",
        "LEFT WINDOWS" | "RIGHT WINDOWS" | "WINDOWS" => "WIN",
        "CAPS LOCK" => "CAPSLOCK",
        "PAGE UP" => "PAGEUP",
        "PAGE DOWN" => "PAGEDOWN",
        "DELETE" => "DEL",
        "INSERT" => "INS",
        "PRINT SCREEN" => "PRINTSCREEN",
        "NUM LOCK" => "NUMLOCK",
        "SCROLL LOCK" => "SCROLLLOCK",
        _ => &key,
    };
    if key_code(alias).is_some() {
        Some(alias.to_string())
    } else {
        None
    }
}

pub fn key_code(s: &str) -> Option<u32> {
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(u32::from(b));
        }
    }
    if let Some(n) = s.strip_prefix('F').and_then(|v| v.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6f + n);
    }
    if let Some(n) = s.strip_prefix("NUM").and_then(|v| v.parse::<u32>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    Some(match s {
        "LMB" => 0x01,
        "RMB" => 0x02,
        "MMB" => 0x04,
        "X1" => 0x05,
        "X2" => 0x06,
        "BACKSPACE" => 0x08,
        "TAB" => 0x09,
        "ENTER" => 0x0D,
        "SHIFT" => 0x10,
        "CTRL" => 0x11,
        "ALT" => 0x12,
        "PAUSE" => 0x13,
        "CAPSLOCK" => 0x14,
        "ESC" => 0x1B,
        "SPACE" => 0x20,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "PRINTSCREEN" => 0x2C,
        "INS" => 0x2D,
        "DEL" => 0x2E,
        "WIN" => 0x5B,
        "NUM*" => 0x6A,
        "NUM+" => 0x6B,
        "NUM-" => 0x6D,
        "NUM." => 0x6E,
        "NUM/" => 0x6F,
        "NUMLOCK" => 0x90,
        "SCROLLLOCK" => 0x91,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        _ => return None,
    })
}
pub fn key_name(vk: u32) -> Option<String> {
    let vk = match vk {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        0x5C => 0x5B,
        _ => vk,
    };
    if (0x41..=0x5A).contains(&vk) || (0x30..=0x39).contains(&vk) {
        return char::from_u32(vk).map(|c| c.to_string());
    }
    if (0x70..=0x87).contains(&vk) {
        return Some(format!("F{}", vk - 0x6F));
    }
    if (0x60..=0x69).contains(&vk) {
        return Some(format!("NUM{}", vk - 0x60));
    }
    const NAMES: &[&str] = &[
        "LMB",
        "RMB",
        "MMB",
        "X1",
        "X2",
        "BACKSPACE",
        "TAB",
        "ENTER",
        "SHIFT",
        "CTRL",
        "ALT",
        "PAUSE",
        "CAPSLOCK",
        "ESC",
        "SPACE",
        "PAGEUP",
        "PAGEDOWN",
        "END",
        "HOME",
        "LEFT",
        "UP",
        "RIGHT",
        "DOWN",
        "PRINTSCREEN",
        "INS",
        "DEL",
        "WIN",
        "NUM*",
        "NUM+",
        "NUM-",
        "NUM.",
        "NUM/",
        "NUMLOCK",
        "SCROLLLOCK",
        ";",
        "=",
        ",",
        "-",
        ".",
        "/",
        "`",
        "[",
        "\\",
        "]",
        "'",
    ];
    NAMES
        .iter()
        .find(|s| key_code(s) == Some(vk))
        .map(|s| s.to_string())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyStats {
    pub count: u64,
    pub peak: u32,
    pub active: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub total: u64,
    pub keys: BTreeMap<String, KeyStats>,
}
#[derive(Clone, Debug)]
pub struct Segment {
    pub start: f64,
    pub end: Option<f64>,
}
#[derive(Clone, Debug, Default)]
pub struct Activity {
    pub down: bool,
    pub segments: VecDeque<Segment>,
    pub recent: VecDeque<f64>,
    pub last: Option<f64>,
    pub shown_at: f64,
    pub session: u64,
}
#[derive(Default)]
pub struct Engine {
    pub keys: HashMap<String, Activity>,
    pub stats: Stats,
    pub dirty: bool,
    pub recent: VecDeque<f64>,
    pub paused: bool,
}
impl Engine {
    pub fn event(&mut self, key: &str, down: bool, now: f64, config: &Config) -> bool {
        if self.paused || !config.keys().any(|k| k == key) {
            return false;
        }
        let a = self.keys.entry(key.to_string()).or_default();
        if a.down == down {
            return false;
        }
        a.down = down;
        if down {
            let previous = a.last;
            if previous.is_none_or(|last| now - last > config.appearance.idle_seconds) {
                a.shown_at = now;
                a.session = 0;
            }
            a.session += 1;
            a.recent.push_back(now);
            a.segments.push_back(Segment {
                start: now,
                end: None,
            });
            while a.segments.len() > 128 {
                a.segments.pop_front();
            }
            a.recent.retain(|t| now - t <= 1.0);
            let stats = self.stats.keys.entry(key.to_string()).or_default();
            stats.count += 1;
            stats.peak = stats.peak.max(a.recent.len() as u32);
            if let Some(last) = previous {
                stats.active += (now - last).clamp(0.0, 2.0);
            }
            self.stats.total += 1;
            self.recent.push_back(now);
            self.dirty = true;
        } else if let Some(segment) = a.segments.back_mut() {
            segment.end = Some(now);
        }
        a.last = Some(now);
        true
    }
    pub fn release_all(&mut self, now: f64) {
        for a in self.keys.values_mut() {
            if a.down {
                a.down = false;
                a.last = Some(now);
                if let Some(s) = a.segments.back_mut() {
                    s.end = Some(now);
                }
            }
        }
    }
    pub fn prune(&mut self, now: f64) {
        self.recent.retain(|t| now - t <= 1.0);
        for a in self.keys.values_mut() {
            a.recent.retain(|t| now - t <= 1.0);
            a.segments
                .retain(|s| s.end.is_none_or(|end| now - end < 12.0));
        }
    }
    pub fn reset(&mut self) {
        self.stats = Stats::default();
        self.keys.clear();
        self.recent.clear();
        self.dirty = true;
    }
    pub fn animated(&self, now: f64, config: &Config) -> bool {
        self.keys.values().any(|a| {
            a.down
                || !a.recent.is_empty()
                || a.last.is_some_and(|t| {
                    now - t
                        < (config.appearance.trail_length / config.appearance.trail_speed) as f64
                            + 0.4
                        || (config.appearance.auto_hide
                            && now - t >= (config.appearance.idle_seconds - 1.1).max(0.0)
                            && now - t < config.appearance.idle_seconds + 0.35)
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_key_broadcast_does_not_duplicate_physical_count() {
        let mut c = Config::default();
        c.tracks.push(c.tracks[0].clone());
        c.tracks[2].id = 3;
        let mut e = Engine::default();
        assert!(e.event("W", true, 1.0, &c));
        assert!(!e.event("W", true, 1.01, &c));
        assert_eq!(
            c.tracks
                .iter()
                .filter(|t| t.keys.iter().any(|b| b.key == "W") && e.keys["W"].down)
                .count(),
            2
        );
        assert_eq!(e.stats.total, 1);
        e.event("W", false, 1.1, &c);
        assert!(!e.keys["W"].down);
        assert!(e.keys["W"].segments[0].end.is_some());
    }
    #[test]
    fn unknown_keys_are_not_recorded_and_pausing_releases_keys() {
        let c = Config::default();
        let mut e = Engine::default();
        assert!(!e.event("P", true, 0.0, &c));
        assert!(e.keys.is_empty());
        e.event("W", true, 1.0, &c);
        e.release_all(2.0);
        e.paused = true;
        assert!(!e.keys["W"].down);
        assert!(!e.event("W", true, 3.0, &c));
    }
    #[test]
    fn supported_key_names_roundtrip() {
        for vk in 0..256 {
            if let Some(name) = key_name(vk) {
                assert!(key_code(&name).is_some(), "{name}");
            }
        }
        assert_eq!(normalize_key("left ctrl").as_deref(), Some("CTRL"));
        assert_eq!(key_name(0xA3).as_deref(), Some("CTRL"));
        assert!(normalize_key("arbitrary text").is_none());
    }
}
