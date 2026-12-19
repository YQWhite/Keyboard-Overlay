use egui::{Pos2, Vec2, pos2};

pub struct TrackDrag {
    pub id: u64,
    origin: Pos2,
    pointer_origin: Pos2,
}
impl TrackDrag {
    pub fn new(id: u64, x: f32, y: f32, pointer_origin: Pos2) -> Self {
        Self {
            id,
            origin: pos2(x, y),
            pointer_origin,
        }
    }
    pub fn position(&self, pointer: Pos2, canvas_size: Vec2) -> Pos2 {
        let delta = (pointer - self.pointer_origin) / canvas_size * 100.0;
        pos2(
            (self.origin.x + delta.x).clamp(0.0, 100.0),
            (self.origin.y + delta.y).clamp(0.0, 100.0),
        )
    }
}

pub fn snap(value: f32, targets: &[f32], threshold: f32, enabled: bool, ctrl: bool) -> Option<f32> {
    if !enabled || ctrl {
        return None;
    }
    targets
        .iter()
        .copied()
        .filter(|t| (t - value).abs() <= threshold)
        .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;
    #[test]
    fn a_drag_can_leave_a_snap_target_with_slow_mouse_movement() {
        let drag = TrackDrag::new(1, 50.0, 50.0, pos2(100.0, 100.0));
        let mut x = 50.0;
        for frame in 1..=20 {
            let p = drag.position(pos2(100.0 + frame as f32, 100.0), vec2(1000.0, 500.0));
            x = snap(p.x, &[50.0], 0.7, true, false).unwrap_or(p.x);
        }
        assert_eq!(x, 52.0);
    }
    #[test]
    fn ctrl_bypasses_snapping_without_changing_the_drag_origin_or_snap_setting() {
        let drag = TrackDrag::new(1, 50.0, 50.0, pos2(100.0, 100.0));
        let p = drag.position(pos2(103.0, 102.0), vec2(1000.0, 500.0));
        assert_eq!(snap(p.x, &[50.0], 0.7, true, false), Some(50.0));
        assert_eq!(snap(p.x, &[50.0], 0.7, true, true), None);
        assert_eq!(snap(p.x, &[50.0], 0.7, true, false), Some(50.0));
        assert!(p.x > 50.0 && p.y > 50.0);
    }
}
