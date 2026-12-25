use crate::shared::domain::config::OcrEngineChoice;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineKind {
    Vision,
    Oar,
    Command,
    Http,
}

impl EngineKind {
    pub fn for_choice(choice: OcrEngineChoice) -> Self {
        Self::for_choice_on(choice, std::env::consts::OS)
    }

    pub fn for_choice_on(choice: OcrEngineChoice, os: &str) -> Self {
        match choice {
            OcrEngineChoice::Vision => EngineKind::Vision,
            OcrEngineChoice::Oar => EngineKind::Oar,
            OcrEngineChoice::Command => EngineKind::Command,
            OcrEngineChoice::Http => EngineKind::Http,
            OcrEngineChoice::Auto if os == "macos" => EngineKind::Vision,
            OcrEngineChoice::Auto => EngineKind::Oar,
        }
    }

    pub fn needs_onnx_runtime(self) -> bool {
        self == EngineKind::Oar
    }

    pub fn label(self) -> &'static str {
        match self {
            EngineKind::Vision => "Apple Vision",
            EngineKind::Oar => "oar-ocr",
            EngineKind::Command => "your OCR command",
            EngineKind::Http => "your OCR endpoint",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_picks_vision_on_macos_and_oar_everywhere_else() {
        assert_eq!(
            EngineKind::for_choice_on(OcrEngineChoice::Auto, "macos"),
            EngineKind::Vision
        );
        for os in ["linux", "windows", "freebsd"] {
            assert_eq!(
                EngineKind::for_choice_on(OcrEngineChoice::Auto, os),
                EngineKind::Oar,
                "{os}"
            );
        }
    }

    #[test]
    fn an_explicit_engine_is_kept_on_every_platform() {
        for os in ["macos", "linux"] {
            assert_eq!(
                EngineKind::for_choice_on(OcrEngineChoice::Vision, os),
                EngineKind::Vision
            );
            assert_eq!(
                EngineKind::for_choice_on(OcrEngineChoice::Oar, os),
                EngineKind::Oar
            );
        }
    }

    #[test]
    fn only_oar_needs_onnx_runtime() {
        assert!(EngineKind::Oar.needs_onnx_runtime());
        for kind in [EngineKind::Vision, EngineKind::Command, EngineKind::Http] {
            assert!(!kind.needs_onnx_runtime(), "{kind:?}");
        }
    }
}
