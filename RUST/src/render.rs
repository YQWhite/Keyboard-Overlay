use crate::{model::*, trails};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};
use std::collections::HashMap;

pub const CHROMA: Color32 = Color32::from_rgb(0, 255, 0);
#[derive(Clone)]
pub struct Scene {
    pub config: Config,
    pub keys: HashMap<String, Activity>,
    pub stats: Stats,
    pub now: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub rect: Rect,
    pub scale: f32,
    pub canvas: Vec2,
}
impl Transform {
    pub fn fit(available: Rect, width: u32, height: u32) -> Self {
        let canvas = vec2(width as f32, height as f32);
        let scale = (available.width() / canvas.x).min(available.height() / canvas.y);
        Self {
            rect: Rect::from_center_size(available.center(), canvas * scale),
            scale,
            canvas,
        }
    }
    pub fn point(self, p: Pos2) -> Pos2 {
        self.rect.min + p.to_vec2() * self.scale
    }
    #[cfg(test)]
    pub fn unpoint(self, p: Pos2) -> Pos2 {
        ((p - self.rect.min) / self.scale).to_pos2()
    }
    pub fn rect(self, r: Rect) -> Rect {
        Rect::from_min_max(self.point(r.min), self.point(r.max))
    }
}

pub struct KeyGeometry {
    pub index: usize,
    pub rect: Rect,
    pub alpha: f32,
    pub motion: Vec2,
}
pub fn visibility(
    binding: &Binding,
    a: Option<&Activity>,
    now: f64,
    style: &Appearance,
    show_all: bool,
) -> (f32, Motion) {
    if show_all || !style.auto_hide || !binding.auto_hide {
        return (1.0, Motion::Fade);
    }
    let Some(a) = a else {
        return (0.0, binding.show_motion);
    };
    let since_last = now - a.last.unwrap_or(now);
    if a.down || since_last <= style.idle_seconds {
        let alpha = if style.animations {
            ease(((now - a.shown_at) / 0.18) as f32)
        } else {
            1.0
        };
        (alpha, binding.show_motion)
    } else {
        let alpha = if style.animations {
            1.0 - ease(((since_last - style.idle_seconds) / 0.25) as f32)
        } else {
            0.0
        };
        (alpha, binding.hide_motion)
    }
}
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// All outputs use this function in canvas units. DPI and window size enter only in Transform.
pub fn geometry(track: &Track, scene: &Scene, show_all: bool) -> Vec<KeyGeometry> {
    let style = &scene.config.appearance;
    let size = style.key_size * style.scale;
    let gap = style.gap * style.scale;
    let cell_height = size
        + if style.show_counts || style.show_kps {
            22.0 * style.scale
        } else {
            0.0
        };
    let vertical = track.direction.vertical_stack();
    let main_size = if vertical { cell_height } else { size };
    let anchor = pos2(
        track.x * scene.config.output.canvas_width as f32 / 100.0,
        track.y * scene.config.output.canvas_height as f32 / 100.0,
    );
    let vis: Vec<_> = track
        .keys
        .iter()
        .map(|b| visibility(b, scene.keys.get(&b.key), scene.now, style, show_all))
        .collect();
    let compact = style.auto_hide && style.compact && !show_all;
    let weights: Vec<f32> = vis
        .iter()
        .map(|(a, _)| if compact { *a } else { 1.0 })
        .collect();
    let occupied = weights.iter().sum::<f32>() * (main_size + gap) - gap;
    let full = track.keys.len() as f32 * (main_size + gap) - gap;
    let origin = match style.compact_align {
        CompactAlign::Start if compact => -full / 2.0,
        CompactAlign::End if compact => full / 2.0 - occupied,
        _ => -occupied / 2.0,
    };
    let mut cursor = origin;
    track
        .keys
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let (alpha, motion) = vis[i];
            let main_center = cursor + main_size * weights[i] / 2.0;
            cursor += (main_size + gap) * weights[i];
            let center = if vertical {
                anchor + vec2(0.0, main_center - (cell_height - size) / 2.0)
            } else {
                anchor + vec2(main_center, -(cell_height - size) / 2.0)
            };
            let offset = (1.0 - alpha) * 16.0 * style.scale;
            let motion = match motion {
                Motion::Fade => Vec2::ZERO,
                Motion::Up => vec2(0.0, -offset),
                Motion::Down => vec2(0.0, offset),
                Motion::Left => vec2(-offset, 0.0),
                Motion::Right => vec2(offset, 0.0),
            };
            KeyGeometry {
                index: i,
                rect: Rect::from_center_size(center, vec2(size, size)),
                alpha,
                motion,
            }
        })
        .collect()
}

pub fn bounds(track: &Track, scene: &Scene, transform: Transform) -> Rect {
    let mut rect = Rect::NOTHING;
    for g in geometry(track, scene, true) {
        rect = rect.union(g.rect);
    }
    if !rect.is_positive() {
        rect = Rect::from_center_size(
            pos2(
                track.x * transform.canvas.x / 100.0,
                track.y * transform.canvas.y / 100.0,
            ),
            vec2(52.0, 52.0),
        );
    }
    transform.rect(rect).expand(6.0)
}

pub fn paint(painter: &Painter, available: Rect, scene: &Scene, show_all: bool) -> Transform {
    let t = Transform::fit(
        available,
        scene.config.output.canvas_width,
        scene.config.output.canvas_height,
    );
    let p = painter.with_clip_rect(t.rect.intersect(painter.clip_rect()));
    for track in scene.config.tracks.iter().filter(|t| t.enabled) {
        for g in geometry(track, scene, show_all) {
            if g.alpha <= 0.001 {
                continue;
            }
            let b = &track.keys[g.index];
            let rect = t.rect(g.rect.translate(g.motion));
            let a = scene.keys.get(&b.key);
            let style = &scene.config.appearance;
            let active = a.is_some_and(|a| a.down);
            let recent_release = a
                .filter(|a| !a.down)
                .and_then(|a| a.last)
                .map(|last| 1.0 - ease(((scene.now - last) / 0.16) as f32))
                .unwrap_or(0.0);
            let intensity = if active {
                1.0
            } else if style.animations {
                recent_release
            } else {
                0.0
            };
            let color = Color32::from_rgb(b.color[0], b.color[1], b.color[2]);
            let unit = t.scale * style.scale;
            if let Some(a) = a {
                let spans = trails::spans(a, scene.now, style.trail_speed, style.trail_length);
                if !spans.is_empty() {
                    p.add(trails::mesh(
                        rect,
                        track.direction,
                        &spans,
                        trails::Brush {
                            color,
                            alpha: g.alpha,
                            unit,
                            length: style.trail_length,
                            pixels_per_point: p.ctx().pixels_per_point(),
                        },
                    ));
                }
            }
            let press = if style.animations && active {
                a.and_then(|a| a.segments.back())
                    .map(|s| ease(((scene.now - s.start) / 0.07) as f32))
                    .unwrap_or(1.0)
            } else {
                intensity
            };
            let key_rect = rect.shrink(2.0 * unit * press);
            let radius = (style.radius * unit).clamp(0.0, 255.0) as u8;
            if intensity > 0.0 {
                for glow in (1..=3).rev() {
                    p.rect_filled(
                        key_rect.expand(glow as f32 * 2.0 * unit),
                        radius,
                        color.gamma_multiply(0.04 * intensity * g.alpha),
                    );
                }
            }
            let fill = Color32::from_rgb(23, 29, 36).lerp_to_gamma(color, intensity * 0.88);
            p.rect(
                key_rect,
                radius,
                fill.gamma_multiply(style.opacity * g.alpha),
                Stroke::new(
                    unit.max(0.5),
                    color.gamma_multiply((0.4 + intensity * 0.6) * g.alpha),
                ),
                StrokeKind::Inside,
            );
            let label = b.display_label();
            let font_size =
                (20.0 * unit).min(rect.width() / (label.chars().count().max(1) as f32 * 0.65));
            let text_color = if intensity > 0.5 {
                Color32::from_rgb(11, 21, 26)
            } else {
                Color32::from_rgb(235, 242, 246)
            };
            p.text(
                key_rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(font_size.max(1.0)),
                text_color.gamma_multiply(g.alpha),
            );
            if style.show_counts || style.show_kps {
                let count = if style.session_count {
                    a.map(|a| a.session).unwrap_or(0)
                } else {
                    scene.stats.keys.get(&b.key).map(|s| s.count).unwrap_or(0)
                };
                let kps = a
                    .map(|a| a.recent.iter().filter(|t| scene.now - **t <= 1.0).count())
                    .unwrap_or(0);
                let text = match (style.show_counts, style.show_kps) {
                    (true, true) => format!("{count}  ·  {kps}/s"),
                    (true, false) => count.to_string(),
                    _ => format!("{kps}/s"),
                };
                p.text(
                    pos2(rect.center().x, rect.bottom() + 11.0 * unit),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(11.0 * unit),
                    Color32::from_rgb(170, 186, 195).gamma_multiply(g.alpha),
                );
            }
        }
    }
    t
}

pub fn grid(p: &Painter, rect: Rect, width: u32, height: u32, dots: bool) {
    p.rect_filled(rect, 10, Color32::from_rgb(13, 18, 25));
    let t = Transform::fit(rect.shrink(1.0), width, height);
    if dots {
        for x in 1..40 {
            for y in 1..23 {
                p.circle_filled(
                    pos2(
                        t.rect.left() + t.rect.width() * x as f32 / 40.0,
                        t.rect.top() + t.rect.height() * y as f32 / 23.0,
                    ),
                    0.7,
                    Color32::from_rgb(39, 48, 60),
                );
            }
        }
        p.line_segment(
            [t.rect.left_center(), t.rect.right_center()],
            Stroke::new(0.5_f32, Color32::from_rgb(39, 51, 59)),
        );
        p.line_segment(
            [t.rect.center_top(), t.rect.center_bottom()],
            Stroke::new(0.5_f32, Color32::from_rgb(39, 51, 59)),
        );
    }
    p.rect_stroke(
        t.rect,
        0,
        Stroke::new(1.0_f32, Color32::from_rgb(43, 54, 67)),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_desktop_obs_use_identical_canvas_coordinates() {
        let scene = Scene {
            config: Config::default(),
            keys: HashMap::new(),
            stats: Stats::default(),
            now: 1.0,
        };
        for screen in [
            vec2(800.0, 450.0),
            vec2(2560.0, 1440.0),
            vec2(3440.0, 1440.0),
            vec2(1080.0, 1920.0),
        ] {
            let t = Transform::fit(Rect::from_min_size(pos2(31.0, 47.0), screen), 1920, 1080);
            for g in geometry(&scene.config.tracks[0], &scene, true) {
                let back = t.unpoint(t.point(g.rect.center()));
                assert!(back.distance(g.rect.center()) < 0.001);
            }
            assert!((t.rect.width() / t.rect.height() - 16.0 / 9.0).abs() < 0.001);
        }
    }
    #[test]
    fn held_key_never_auto_hides_and_compaction_is_continuous() {
        let mut c = Config::default();
        c.appearance.auto_hide = true;
        c.appearance.compact = true;
        let mut e = Engine::default();
        e.event("W", true, 1.0, &c);
        let mut scene = Scene {
            config: c,
            keys: e.keys,
            stats: Stats::default(),
            now: 100.0,
        };
        assert_eq!(
            geometry(&scene.config.tracks[0], &scene, false)[0].alpha,
            1.0
        );
        let a = scene.keys.get_mut("W").unwrap();
        a.down = false;
        a.last = Some(100.0);
        scene.now = 108.125;
        let g = geometry(&scene.config.tracks[0], &scene, false);
        assert!(g[0].alpha > 0.0 && g[0].alpha < 1.0);
        assert_eq!(g[1].alpha, 0.0);
    }
}
