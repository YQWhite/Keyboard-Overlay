//! Continuous, shared-edge gradient geometry. Only the ends of a trail are rounded.
use crate::model::{Activity, Direction};
use egui::{
    Color32, Pos2, Rect,
    epaint::{Mesh, Vertex, WHITE_UV},
    pos2,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub back: f32,
    pub front: f32,
}

/// Distances in unscaled canvas units. Released presses retain real gaps.
pub fn spans(activity: &Activity, now: f64, speed: f32, length: f32) -> Vec<Span> {
    if length <= 0.0 {
        return Vec::new();
    }
    let mut spans: Vec<_> = activity
        .segments
        .iter()
        .filter_map(|s| {
            let front = ((now - s.start).max(0.0) * f64::from(speed)).min(f64::from(length)) as f32;
            let back = s
                .end
                .map(|end| ((now - end).max(0.0) * f64::from(speed)) as f32)
                .unwrap_or(0.0);
            (front > back).then_some(Span { back, front })
        })
        .collect();
    spans.sort_unstable_by(|a, b| a.back.total_cmp(&b.back));
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        if let Some(last) = merged.last_mut()
            && span.back <= last.front + 0.0001
        {
            last.front = last.front.max(span.front);
        } else {
            merged.push(span);
        }
    }
    merged
}

pub struct Brush {
    pub color: Color32,
    pub alpha: f32,
    pub unit: f32,
    pub length: f32,
    pub pixels_per_point: f32,
}

pub fn mesh(rect: Rect, direction: Direction, spans: &[Span], brush: Brush) -> Mesh {
    let mut mesh = Mesh::default();
    let width = if direction.vertical_stack() {
        rect.height()
    } else {
        rect.width()
    };
    let half_width = width / 2.0;
    let feather = 1.0 / brush.pixels_per_point;
    let map = |cross: f32, distance: f32| -> Pos2 {
        match direction {
            Direction::Up => pos2(rect.center().x + cross, rect.top() - distance),
            Direction::Down => pos2(rect.center().x + cross, rect.bottom() + distance),
            Direction::Left => pos2(rect.left() - distance, rect.center().y + cross),
            Direction::Right => pos2(rect.right() + distance, rect.center().y + cross),
        }
    };
    for span in spans {
        let back = span.back * brush.unit;
        let front = span.front * brush.unit;
        let radius = (3.0 * brush.unit).min(half_width).min((front - back) / 2.0);
        let outer = Span {
            back: back - feather / 2.0,
            front: front + feather / 2.0,
        };
        let inset = (feather / 2.0).min((front - back) / 2.0);
        let inner = Span {
            back: back + inset,
            front: front - inset,
        };
        let outer_radius = radius + feather / 2.0;
        let inner_radius = (radius - inset).max(0.0);
        let mut rows = vec![outer.back, inner.back, inner.front, outer.front];
        // These rows shape only the outer caps, never the gradient boundaries.
        for step in 0..=5 {
            let offset = 1.0 - (step as f32 * std::f32::consts::FRAC_PI_2 / 5.0).cos();
            rows.extend([
                outer.back + outer_radius * offset,
                outer.front - outer_radius * offset,
                inner.back + inner_radius * offset,
                inner.front - inner_radius * offset,
            ]);
        }
        for step in 1..8 {
            rows.push(back + (front - back) * step as f32 / 8.0);
        }
        rows.sort_unstable_by(f32::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 0.00001);
        let base = mesh.vertices.len() as u32;
        for &distance in &rows {
            let outer_width = row_width(distance, outer, half_width + feather / 2.0, outer_radius);
            let inner_width = row_width(
                distance,
                inner,
                (half_width - feather / 2.0).max(0.0),
                inner_radius,
            );
            let coverage =
                ((distance - outer.back).min(outer.front - distance) / feather).clamp(0.0, 1.0);
            let fade = (1.0 - distance.max(0.0) / (brush.length * brush.unit)).clamp(0.0, 1.0);
            let color = brush
                .color
                .gamma_multiply(0.5 * brush.alpha * fade * coverage);
            for (cross, color) in [
                (-outer_width, Color32::TRANSPARENT),
                (-inner_width, color),
                (inner_width, color),
                (outer_width, Color32::TRANSPARENT),
            ] {
                mesh.vertices.push(Vertex {
                    pos: map(cross, distance),
                    uv: WHITE_UV,
                    color,
                });
            }
        }
        for row in 0..rows.len() as u32 - 1 {
            for band in 0..3 {
                let i = base + row * 4 + band;
                mesh.add_triangle(i, i + 1, i + 4);
                mesh.add_triangle(i + 1, i + 5, i + 4);
            }
        }
    }
    mesh
}

fn row_width(distance: f32, span: Span, half_width: f32, radius: f32) -> f32 {
    let edge = (distance - span.back).min(span.front - distance).max(0.0);
    let cap = (radius - edge).max(0.0);
    half_width - radius + (radius * radius - cap * cap).max(0.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Config, Engine, Segment};
    use egui::vec2;

    #[test]
    fn repeat_and_long_hold_form_one_trail_then_release_moves_its_back() {
        let config = Config::default();
        let mut engine = Engine::default();
        engine.event("W", true, 1.0, &config);
        for repeat in 1..200 {
            engine.event("W", true, 1.0 + repeat as f64 * 0.05, &config);
        }
        assert_eq!(engine.keys["W"].segments.len(), 1);
        assert_eq!(
            spans(&engine.keys["W"], 11.0, 240.0, 240.0),
            [Span {
                back: 0.0,
                front: 240.0
            }]
        );
        engine.event("W", false, 11.0, &config);
        assert_eq!(
            spans(&engine.keys["W"], 11.25, 240.0, 240.0),
            [Span {
                back: 60.0,
                front: 240.0
            }]
        );
        assert!(spans(&engine.keys["W"], 12.0, 240.0, 240.0).is_empty());
        assert_eq!(engine.stats.total, 1);
    }

    #[test]
    fn touching_or_overlapping_trails_merge_but_real_release_gaps_survive() {
        let mut a = Activity::default();
        a.segments.extend([
            Segment {
                start: 1.0,
                end: Some(1.5),
            },
            Segment {
                start: 1.5,
                end: Some(2.0),
            },
            Segment {
                start: 1.8,
                end: Some(2.2),
            },
            Segment {
                start: 2.4,
                end: None,
            },
        ]);
        assert_eq!(
            spans(&a, 2.5, 100.0, 600.0),
            [
                Span {
                    back: 0.0,
                    front: 10.0
                },
                Span {
                    back: 30.0,
                    front: 150.0
                }
            ]
        );
        assert!(spans(&a, 2.5, 100.0, 0.0).is_empty());
    }

    #[test]
    fn held_gradient_has_no_gaps_or_narrowing_at_slice_boundaries_in_any_direction() {
        let rect = Rect::from_center_size(pos2(300.0, 300.0), vec2(52.0, 52.0));
        for direction in Direction::ALL {
            let mesh = mesh(
                rect,
                direction,
                &[Span {
                    back: 0.0,
                    front: 240.0,
                }],
                Brush {
                    color: Color32::WHITE,
                    alpha: 1.0,
                    unit: 1.0,
                    length: 240.0,
                    pixels_per_point: 1.5,
                },
            );
            // The old independent rounded slices left holes near each edge every 30 units.
            for boundary in 1..8 {
                for shift in [-0.5, 0.0, 0.5] {
                    let d = boundary as f32 * 30.0 + shift;
                    let point = match direction {
                        Direction::Up => pos2(rect.left() + 1.0, rect.top() - d),
                        Direction::Down => pos2(rect.left() + 1.0, rect.bottom() + d),
                        Direction::Left => pos2(rect.left() - d, rect.top() + 1.0),
                        Direction::Right => pos2(rect.right() + d, rect.top() + 1.0),
                    };
                    assert!(
                        mesh.triangles().any(|tri| {
                            let v = tri.map(|i| mesh.vertices[i as usize]);
                            let side = |a: Pos2, b: Pos2, p: Pos2| (b - a).rot90().dot(p - a);
                            let area = side(v[0].pos, v[1].pos, v[2].pos);
                            let sides = [
                                side(v[0].pos, v[1].pos, point),
                                side(v[1].pos, v[2].pos, point),
                                side(v[2].pos, v[0].pos, point),
                            ];
                            v.iter().all(|v| v.color.a() > 0)
                                && area.abs() > 0.000001
                                && (sides.iter().all(|s| *s >= -0.00001)
                                    || sides.iter().all(|s| *s <= 0.00001))
                        }),
                        "gap at {direction:?} distance {d}"
                    );
                }
            }
        }
    }
}
