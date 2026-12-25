//! Folders inside projects that a build or an install makes again.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ArtifactKind {
    NodeModules,
    WebBuild,
    RustTarget,
    PythonEnv,
    CocoaPods,
    SwiftBuild,
    Gradle,
}

impl ArtifactKind {
    pub const ALL: [ArtifactKind; 7] = [
        ArtifactKind::NodeModules,
        ArtifactKind::WebBuild,
        ArtifactKind::RustTarget,
        ArtifactKind::PythonEnv,
        ArtifactKind::CocoaPods,
        ArtifactKind::SwiftBuild,
        ArtifactKind::Gradle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ArtifactKind::NodeModules => "node_modules",
            ArtifactKind::WebBuild => "Web build caches",
            ArtifactKind::RustTarget => "Rust target",
            ArtifactKind::PythonEnv => "Python environments",
            ArtifactKind::CocoaPods => "CocoaPods",
            ArtifactKind::SwiftBuild => "Swift builds",
            ArtifactKind::Gradle => "Gradle caches",
        }
    }

    pub fn how_to_rebuild(self) -> &'static str {
        match self {
            ArtifactKind::NodeModules => "npm / pnpm / yarn install",
            ArtifactKind::WebBuild => "the next dev or build run",
            ArtifactKind::RustTarget => "cargo build",
            ArtifactKind::PythonEnv => "create the environment and install again",
            ArtifactKind::CocoaPods => "pod install",
            ArtifactKind::SwiftBuild => "swift build",
            ArtifactKind::Gradle => "the next Gradle run",
        }
    }

    /// Files beside the folder that prove a tool can make it again.
    pub fn markers(self) -> &'static [&'static str] {
        match self {
            ArtifactKind::NodeModules | ArtifactKind::WebBuild => &["package.json"],
            ArtifactKind::RustTarget => &["Cargo.toml"],
            ArtifactKind::PythonEnv => {
                &["pyproject.toml", "requirements.txt", "uv.lock", "Pipfile"]
            }
            ArtifactKind::CocoaPods => &["Podfile"],
            ArtifactKind::SwiftBuild => &["Package.swift"],
            ArtifactKind::Gradle => {
                &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"]
            }
        }
    }

    pub fn of_folder(name: &[u8]) -> Option<ArtifactKind> {
        Some(match name {
            b"node_modules" => ArtifactKind::NodeModules,
            b".next" | b".nuxt" | b".turbo" | b".svelte-kit" | b".parcel-cache" => {
                ArtifactKind::WebBuild
            }
            b"target" => ArtifactKind::RustTarget,
            b".venv" | b"venv" => ArtifactKind::PythonEnv,
            b"Pods" => ArtifactKind::CocoaPods,
            b".build" => ArtifactKind::SwiftBuild,
            b".gradle" => ArtifactKind::Gradle,
            _ => return None,
        })
    }

    /// A bit per kind that `name` is a marker of.
    pub(crate) fn marked_by(name: &[u8]) -> u8 {
        let mut bits = 0;
        for (i, kind) in Self::ALL.iter().enumerate() {
            if kind.markers().iter().any(|m| m.as_bytes() == name) {
                bits |= 1 << i;
            }
        }
        bits
    }

    pub(crate) fn bit(self) -> u8 {
        1 << Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}
