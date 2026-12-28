//! What can be downloaded for the voice, and where it lies. Every file is
//! named with its size and its SHA-256; nothing is taken that differs.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Where the files come from, and where these places send one on to.
pub const HOSTS: &[&str] = &[
    "github.com:443",
    "release-assets.githubusercontent.com:443",
    "objects.githubusercontent.com:443",
    "huggingface.co:443",
    "*.huggingface.co:443",
    "*.hf.co:443",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    /// Speech to text.
    Listen,
    /// Text to speech.
    Read,
}

/// One file as it is published.
#[derive(Debug, Clone, Copy)]
pub struct Part {
    pub url: &'static str,
    /// The name it gets in the folder.
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// A model one can choose.
#[derive(Debug, Clone, Copy)]
pub struct Pack {
    pub id: &'static str,
    pub what: Use,
    pub title: &'static str,
    pub about: &'static str,
    pub licence: &'static str,
    pub licence_url: &'static str,
    /// Knows only English.
    pub english: bool,
    pub parts: &'static [Part],
}

pub const LISTEN: &str = "parakeet-unified-en";
pub const READ: &str = "phonon-31m-en";

pub const PACKS: &[Pack] = &[
    Pack {
        id: LISTEN,
        what: Use::Listen,
        title: "Parakeet Unified",
        about: "English. The best with code in our tests, the quickest, and it learns the names of your project.",
        licence: "NVIDIA Open Model License",
        licence_url: "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/",
        english: true,
        parts: &[Part {
            url: "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/843b1b175ace04f5a89d379c79e2518c0d065b25/parakeet-unified-en-0.6b-Q4_K_M.gguf",
            name: "model.gguf",
            bytes: 477_274_496,
            sha256: "a8bf3de2b393bd14ead5a858c3748d5e3b07a20fdeabdd3b498fba4f463fa929",
        }],
    },
    Pack {
        id: "moonshine-streaming-medium",
        what: Use::Listen,
        title: "Moonshine Medium",
        about: "English. A smaller download, as exact, but slower and it takes more memory while you talk.",
        licence: "MIT",
        licence_url: "https://huggingface.co/UsefulSensors/moonshine-streaming-medium",
        english: true,
        parts: &[Part {
            url: "https://huggingface.co/handy-computer/moonshine-streaming-medium-gguf/resolve/56302cde2ae162d1357a833d91775bcd06e91e1b/moonshine-streaming-medium-Q8_0.gguf",
            name: "model.gguf",
            bytes: 295_793_568,
            sha256: "f7c9564249b508f6012927ec4f9e536087da53a7047f858ca9975bea5f75299e",
        }],
    },
    Pack {
        id: "nemotron-3.5-asr",
        what: Use::Listen,
        title: "Nemotron 3.5",
        about: "32 languages, Hindi and German among them. In English it is less exact with code than the others.",
        licence: "OpenMDW 1.1",
        licence_url: "https://openmdw.ai/license/1-1/",
        english: false,
        parts: &[Part {
            url: "https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/resolve/53ce288f69326b415aeef030cfcb02a08a8096dd/nemotron-3.5-asr-streaming-0.6b-Q4_K_M.gguf",
            name: "model.gguf",
            bytes: 495_831_520,
            sha256: "41c99fa5fb6f3d35f68e79adc3e755eca2232a8d921178bd647b71194792b8fd",
        }],
    },
    Pack {
        id: READ,
        what: Use::Read,
        title: "Phonon 31M",
        about: "English, with four voices. A sentence is ready in a fifth of a second.",
        licence: "Apache 2.0",
        licence_url: "https://huggingface.co/gradium/phonon-31m-en",
        english: true,
        parts: &[
            Part {
                url: "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/model.q8.gguf",
                name: "model.q8.gguf",
                bytes: 64_512_352,
                sha256: "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae",
            },
            Part {
                url: "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/config.json",
                name: "config.json",
                bytes: 4_634,
                sha256: "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85",
            },
            Part {
                url: "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/tokenizer.json",
                name: "tokenizer.json",
                bytes: 277_967,
                sha256: "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936",
            },
            Part {
                url: "https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36/voices/LMDIYE0Oa377Qh6Z.safetensors",
                name: "voices/Easton.safetensors",
                bytes: 256_136,
                sha256: "45c582673cb20edb04ddcca2b5a8865ddfb0a82599efadb269021e87d20fbdd4",
            },
            Part {
                url: "https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36/voices/NbpkqMVS3CJeq2j8.safetensors",
                name: "voices/Zoey.safetensors",
                bytes: 256_136,
                sha256: "97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23",
            },
            Part {
                url: "https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36/voices/YyKcxPG7iIgS3jsK.safetensors",
                name: "voices/Hugh.safetensors",
                bytes: 256_136,
                sha256: "3169d74b47a54d1eb15e4c243f56393abe9fe90c7e1c308ecf96ee67618b152a",
            },
            Part {
                url: "https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36/voices/gDT1nz7Ie36ZhL-C.safetensors",
                name: "voices/Imogen.safetensors",
                bytes: 256_136,
                sha256: "1980ab3c35fa98a25b5f3b5e643fd852e14ca8a12a4a26b06aaf1abf2a8c68b1",
            },
        ],
    },
];

macro_rules! listen {
    ($file:literal, $bytes:literal, $sha:literal) => {
        Some(Part {
            url: concat!(
                "https://github.com/handy-computer/transcribe.cpp/releases/download/v0.6.0/transcribe-native-0.6.0-",
                $file
            ),
            name: $file,
            bytes: $bytes,
            sha256: $sha,
        })
    };
}
macro_rules! read {
    ($file:literal, $bytes:literal, $sha:literal) => {
        Some(Part {
            url: concat!(
                "https://github.com/gradium-ai/xn-ptts/releases/download/v0.10.2/ptts-0.10.2-",
                $file
            ),
            name: $file,
            bytes: $bytes,
            sha256: $sha,
        })
    };
}

/// The engine for this computer; none where there is no build of it.
#[must_use]
pub fn engine(what: Use, os: &str, arch: &str) -> Option<Part> {
    match (what, os, arch) {
        (Use::Listen, "macos", "aarch64") => listen!(
            "macos-arm64-metal.tar.gz",
            2_823_711,
            "fd0449374270bf29e38669dbb503d9ab646b0ee6f04a6fff208f2e76c41bde2a"
        ),
        (Use::Listen, "macos", "x86_64") => listen!(
            "macos-x86_64-cpu.tar.gz",
            1_913_238,
            "0b5382a82b973c6d2bed58a6fb309af0eb863fc3296a220d5f548dc2c7c3967f"
        ),
        (Use::Listen, "linux", "x86_64") => listen!(
            "linux-x86_64-cpu-vulkan.tar.gz",
            22_614_272,
            "6c5825c73f98f7413c66450fabb31e9c3213434f9491356aa78e09ea8964da6d"
        ),
        (Use::Listen, "linux", "aarch64") => listen!(
            "linux-aarch64-cpu-vulkan.tar.gz",
            18_271_700,
            "22f68478b923c78cb3a9bd2e7a014dc3f978397db81cffc379d47c53299184f4"
        ),
        (Use::Listen, "windows", "x86_64") => listen!(
            "windows-x86_64-cpu-vulkan.tar.gz",
            18_044_508,
            "d30604227513b5b6545544940806379b5d4e2349efd47265d4db6611cdab453f"
        ),
        (Use::Read, "macos", "aarch64") => read!(
            "aarch64-apple-darwin.tar.gz",
            8_772_646,
            "3211bcb6ab0b8774326c10fe2b0e6e0fe3f745962820e1d436bf93d25d48f05e"
        ),
        (Use::Read, "macos", "x86_64") => read!(
            "x86_64-apple-darwin.tar.gz",
            8_999_786,
            "d94686374cd8d6c4eb3e1d6b11a0191c8b6bf2e512982b5fc10fc78c4e35f43f"
        ),
        (Use::Read, "linux", "x86_64") => read!(
            "x86_64-unknown-linux-gnu.tar.gz",
            9_593_935,
            "67bc2a03870a1b5df3d5f168e7b33c4ac9cce5a5d2f5587c52f0a5340497ae99"
        ),
        (Use::Read, "linux", "aarch64") => read!(
            "aarch64-unknown-linux-gnu.tar.gz",
            9_320_568,
            "66bc1fac939d28f3be964e94c727225a7b64a2066f310636ba0689c8e1e6b296"
        ),
        (Use::Read, "windows", "x86_64") => read!(
            "x86_64-pc-windows-msvc.zip",
            8_025_189,
            "d7f509b7fc8003a408def89df62c0bfdccdea14dd50e2f781b361ff9b8dfc583"
        ),
        _ => None,
    }
}

/// The engine for the computer this runs on.
#[must_use]
pub fn engine_here(what: Use) -> Option<Part> {
    engine(what, std::env::consts::OS, std::env::consts::ARCH)
}

#[must_use]
pub fn pack(id: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.id == id)
}

/// Where everything lies: `<toolchains>/voice`.
#[derive(Debug, Clone)]
pub struct Place(PathBuf);

impl Place {
    #[must_use]
    pub fn new(toolchains: &Path) -> Self {
        Self(toolchains.join("voice"))
    }
    #[must_use]
    pub fn engine(&self, what: Use) -> PathBuf {
        self.0.join(match what {
            Use::Listen => "transcribe-0.6.0",
            Use::Read => "ptts-0.10.2",
        })
    }
    #[must_use]
    pub fn model(&self, id: &str) -> PathBuf {
        self.0.join("models").join(id)
    }
    #[must_use]
    pub fn downloads(&self) -> PathBuf {
        self.0.join(".downloads")
    }
    /// The file that begins it: the library, or the program.
    #[must_use]
    pub fn starts(&self, what: Use) -> PathBuf {
        self.engine(what).join(match what {
            Use::Listen => crate::engine::library(),
            Use::Read if cfg!(windows) => "ptts.exe",
            Use::Read => "ptts",
        })
    }
    #[must_use]
    pub fn has(&self, p: &Pack) -> bool {
        let dir = self.model(p.id);
        p.parts
            .iter()
            .all(|f| std::fs::metadata(dir.join(f.name)).is_ok_and(|m| m.len() == f.bytes))
    }
    /// What has still to come for a pack: its engine and its files.
    #[must_use]
    pub fn missing(&self, p: &Pack) -> u64 {
        let engine = if self.starts(p.what).is_file() {
            0
        } else {
            engine_here(p.what).map_or(0, |e| e.bytes)
        };
        let dir = self.model(p.id);
        engine
            + p.parts
                .iter()
                .filter(|f| {
                    std::fs::metadata(dir.join(f.name)).map_or(true, |m| m.len() != f.bytes)
                })
                .map(|f| f.bytes)
                .sum::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_named_with_its_sum() {
        let engines = ["macos", "linux", "windows"]
            .iter()
            .flat_map(|os| ["aarch64", "x86_64"].map(|a| (*os, a)))
            .flat_map(|(os, a)| [engine(Use::Listen, os, a), engine(Use::Read, os, a)])
            .flatten();
        for f in PACKS.iter().flat_map(|p| p.parts).copied().chain(engines) {
            assert!(core_fetch::is_sha256(f.sha256), "{}", f.url);
            let (host, _) = core_fetch::target_of(f.url).unwrap_or_default();
            assert!(
                f.url.starts_with("https://") && HOSTS.contains(&host.as_str()),
                "{host}"
            );
        }
        assert!(engine(Use::Listen, "freebsd", "x86_64").is_none());
    }
}
