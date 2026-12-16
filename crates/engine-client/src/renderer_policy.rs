//! Kiosk backend selection and GPU direct-scene default policy.

#[cfg(any(feature = "pi-kiosk", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KioskRenderer {
    Software,
    FemtoVg,
}

#[cfg(any(feature = "pi-kiosk", test))]
impl KioskRenderer {
    pub(crate) fn select(backend: Option<&str>, gpu_available: bool) -> Result<Self, String> {
        let backend = backend.unwrap_or_default().to_ascii_lowercase();
        match backend.as_str() {
            "" | "linuxkms" if gpu_available => Ok(Self::FemtoVg),
            "" | "linuxkms" | "linuxkms-software" => Ok(Self::Software),
            "linuxkms-femtovg" if gpu_available => Ok(Self::FemtoVg),
            "linuxkms-femtovg" => Err(
                "linuxkms-femtovg requires a build with the pi-kiosk-gpu feature; use linuxkms-software for this build".into(),
            ),
            _ => Err(format!(
                "unsupported kiosk SLINT_BACKEND {backend:?}; use linuxkms-software or linuxkms-femtovg"
            )),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Software => "software",
            Self::FemtoVg => "femtovg",
        }
    }
}

/// Native-video scenarios retain their own presentation path; all other
/// scenarios use direct GPU geometry when the FemtoVG GPU kiosk backend is active.
#[cfg(any(test, all(target_os = "linux", feature = "pi-kiosk-gpu")))]
pub(crate) fn direct_scene_default(gpu_active: bool, native_video: bool) -> bool {
    gpu_active && !native_video
}

pub(crate) fn initialize(window: &crate::MainWindow) -> Result<(), String> {
    #[cfg(all(target_os = "linux", feature = "pi-kiosk-gpu"))]
    if i_slint_backend_linuxkms::profiling::overlay_summary()
        .is_some_and(|summary| summary.renderer == "femtovg")
    {
        crate::gpu_text::request(window, crate::gpu_text::Mode::CpuShapeFaces)?;
        crate::raster::publication::request_format(crate::raster::publication::UploadFormat::Rgba)?;
        tracing::info!("GPU defaults: cached triangles, bounded buffers, CPU glyph masks");
    }
    #[cfg(not(all(target_os = "linux", feature = "pi-kiosk-gpu")))]
    let _ = window;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kiosk_prefers_gpu_when_built_and_preserves_explicit_software_recovery() {
        for gpu_available in [false, true] {
            for backend in [None, Some(""), Some("linuxkms")] {
                let selected = KioskRenderer::select(backend, gpu_available).unwrap();
                assert_eq!(
                    selected.name(),
                    if gpu_available { "femtovg" } else { "software" }
                );
            }
            assert_eq!(
                KioskRenderer::select(Some("linuxkms-software"), gpu_available),
                Ok(KioskRenderer::Software)
            );
            for backend in ["linuxkms-femtovgg", "linuxkms-skia", "winit", "software"] {
                assert!(KioskRenderer::select(Some(backend), gpu_available).is_err());
            }
        }
        assert!(KioskRenderer::select(Some("linuxkms-femtovg"), false).is_err());
        let selected = KioskRenderer::select(Some("LINUXKMS-FEMTOVG"), true).unwrap();
        assert_eq!(selected.name(), "femtovg");
    }

    #[test]
    fn direct_scene_defaults_only_apply_to_non_native_video_on_gpu() {
        for gpu in [false, true] {
            for native in [false, true] {
                assert_eq!(direct_scene_default(gpu, native), gpu && !native);
            }
        }
    }
}
