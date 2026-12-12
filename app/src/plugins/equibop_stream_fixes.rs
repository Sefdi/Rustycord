//! EquibopStreamFixes (Equicord `src/equicordplugins/equibopStreamFixes.equibop`, GPL-3.0-or-later):

use dc_media::screen::{
    BITRATE_OVERRIDE_MIN, Overrides, Resolution, Settings as ScreenSettings, Source,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Settings {
    pub keyframe_interval: u64,
    pub min_bitrate_kbps: u32,
    pub prevent_framerate_reduction: bool,
    pub bits_per_pixel_pct: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keyframe_interval: 5000,
            min_bitrate_kbps: 500,
            prevent_framerate_reduction: true,
            bits_per_pixel_pct: 8.0,
        }
    }
}

impl Settings {
    pub(crate) fn bitrates(
        self,
        width: u32,
        height: u32,
        fps: u32,
        default_max_bps: u32,
    ) -> (u32, u32, u32) {
        let pixel_rate = f64::from(width) * f64::from(height) * f64::from(fps);
        let bpp = self.bits_per_pixel_pct.clamp(1.0, 50.0) / 100.0;
        let target = (pixel_rate * bpp).round() as u32;
        let max_bps = default_max_bps;
        let min_bps = self
            .min_bitrate_kbps
            .saturating_mul(1000)
            .clamp(BITRATE_OVERRIDE_MIN.min(max_bps), max_bps);
        let start_bps = target.clamp(min_bps, max_bps);
        (min_bps, start_bps, max_bps)
    }

    pub(crate) fn screen_settings(
        self,
        source: &Source,
        resolution: Resolution,
        fps: u32,
        audio: bool,
    ) -> Option<ScreenSettings> {
        let mut settings = ScreenSettings::new(source, resolution, fps, true, audio)?;
        let default_max = settings.bitrate;
        let (min_bps, start_bps, max_bps) =
            self.bitrates(settings.width, settings.height, settings.fps, default_max);
        settings.overrides = Overrides {
            min_bitrate: Some(min_bps),
            max_bitrate: Some(max_bps),
            start_bitrate: Some(start_bps),
            keyframe_interval_ms: Some(self.keyframe_interval),
            prevent_frame_drop: self.prevent_framerate_reduction,
        };
        settings.validate().ok()?;
        Some(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dc_media::screen::{BITRATE_HIGH, BITRATE_STANDARD, SourceId};

    fn window(width: u32, height: u32) -> Source {
        Source {
            id: SourceId::Window(7),
            name: "Window".into(),
            width,
            height,
            refresh_hz: 60,
            icon: None,
        }
    }

    #[test]
    fn bitrate_overrides_stay_within_the_selected_settings_cap() {
        let settings = Settings::default();
        let (min, start, max) = settings.bitrates(1280, 720, 30, BITRATE_STANDARD);
        assert_eq!((min, start, max), (500_000, 2_211_840, BITRATE_STANDARD));

        let requested = Settings {
            min_bitrate_kbps: 20_000,
            ..settings
        };
        let (min, start, max) = requested.bitrates(1920, 1080, 60, BITRATE_HIGH);
        assert_eq!(
            (min, start, max),
            (BITRATE_HIGH, BITRATE_HIGH, BITRATE_HIGH)
        );
    }

    #[test]
    fn screen_settings_keep_the_capture_size_and_rate() {
        let source = window(1280, 720);
        let built = Settings::default()
            .screen_settings(&source, Resolution::P720, 30, true)
            .expect("720p30");
        assert_eq!((built.width, built.height, built.fps), (1280, 720, 30));
        assert_eq!(built.bitrate, BITRATE_STANDARD);
        assert_eq!(built.overrides.max_bitrate, Some(BITRATE_STANDARD));
        assert_eq!(built.overrides.keyframe_interval_ms, Some(5000));
        assert!(built.overrides.prevent_frame_drop);
    }
}
