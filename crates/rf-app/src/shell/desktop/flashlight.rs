//! Per-view canvas coordinates. No hit regions or wallpaper surfaces are changed.
use crate::settings::Settings;

#[derive(Clone, Copy)]
pub(super) struct Light {
    idle: f32,
    active: f32,
    radius: f32,
    pub delay: u64,
    fade: u64,
}

impl Light {
    pub fn new(s: &Settings, scale: u32) -> Self {
        let idle = s.desktop_idle_alpha.min(255);
        Self {
            idle: f32::from(idle) / 255.,
            active: f32::from(s.desktop_active_alpha.clamp(idle, 255)) / 255.,
            radius: f32::from(s.desktop_light_radius.clamp(10, 2000)) * scale.max(1) as f32 / 100.,
            delay: s.desktop_idle_ms.min(5000).into(),
            fade: s.desktop_fade_ms.min(5000).into(),
        }
    }

    pub fn strength(self, elapsed: u64) -> f32 {
        if elapsed < self.delay {
            1.
        } else if elapsed >= self.delay + self.fade {
            0.
        } else {
            1. - (elapsed - self.delay) as f32 / self.fade as f32
        }
    }

    pub fn alpha(self, distance: f32, strength: f32) -> f32 {
        self.idle + (self.active - self.idle) * strength * (1. - distance / self.radius).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_and_falloff() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(!s.desktop_flashlight && !s.desktop_double_click && !s.desktop_hide_labels);
        let l = Light::new(&s, 150);
        assert_eq!(l.alpha(0., l.strength(500)), 1.);
        assert_eq!(l.alpha(150., l.strength(900)), 0.25);
        assert_eq!(l.alpha(301., 1.), 0.);
        assert_eq!(l.strength(1300), 0.);
    }

    #[test]
    fn imported_values_respect_slider_limits() {
        let s = Settings {
            desktop_light_radius: u16::MAX,
            desktop_idle_ms: u16::MAX,
            desktop_fade_ms: u16::MAX,
            ..Default::default()
        };
        let light = Light::new(&s, 200);
        assert_eq!(light.radius, 4000.);
        assert_eq!(light.strength(5000), 1.);
        assert_eq!(light.strength(7500), 0.5);
        assert_eq!(light.strength(10000), 0.);
    }

    #[test]
    fn instant_fade_and_bad_limits() {
        let s = Settings { desktop_idle_alpha: 999, desktop_active_alpha: 0, desktop_light_radius: 0, desktop_fade_ms: 0, ..Default::default() };
        let l = Light::new(&s, 100);
        assert_eq!(l.alpha(0., 1.), 1.);
        assert_eq!(l.strength(499), 1.);
        assert_eq!(l.strength(500), 0.);
    }
}
