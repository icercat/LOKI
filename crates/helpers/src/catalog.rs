//! What is fetched, from where, and what it must turn out to be. Everything is
//! named by its hash, so a changed file at the other end is never run.

use crate::{Job, default_folder, nvidia_memory};

const LLAMA: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b13665";
const CRISP: &str = "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.61";
const VOX: &str =
    "https://huggingface.co/ggml-org/VoxCPM2-GGUF/resolve/7ea3060b0878d56dc14325b24daadd18de7a943c";
const COHERE: &str = "https://huggingface.co/cstr/cohere-transcribe-2.0-nano-GGUF/resolve/e6ea048e799a67d0d41085ccb48d72f34a6aaecb";

const ARCTIC: &str = "https://huggingface.co/Casual-Autopsy/snowflake-arctic-embed-l-v2.0-gguf/resolve/0995861dc0b106ddd5152bc753718d4e34d1e68b";

const CUDA: &str = "llama-b13665-cuda";
const VOX_MODEL: &str = "VoxCPM2-Q8_0.gguf";
const VOX_SOUND: &str = "mmproj-VoxCPM2-BF16.gguf";
const COHERE_MODEL: &str = "cohere-transcribe-2-nano-q8_0.gguf";
const ARCTIC_MODEL: &str = "snowflake-arctic-embed-l-v2.0-q8_0.gguf";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Unpacked into this folder, which several archives may share.
    Folder(&'static str),
    /// Kept as it is, under this name.
    File(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    pub sha256: &'static str,
    pub bytes: u64,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Helper {
    pub job: Job,
    pub sources: Vec<Source>,
    /// The folder of the program, and its name without an ending.
    pub folder: &'static str,
    pub program: &'static str,
    /// Before the address. `{name}` stands for the path of that file.
    pub arguments: &'static [&'static str],
    /// The variable it reads its key from, or any page could use it.
    pub key_name: &'static str,
    /// Video memory it takes while it runs, in megabytes. Zero without any.
    pub vram_mb: u64,
}

fn source(base: &str, name: &str, sha256: &'static str, bytes: u64, place: Place) -> Source {
    Source {
        url: format!("{base}/{name}"),
        sha256,
        bytes,
        place,
    }
}

/// `llama-server`, for the graphics card in this computer.
fn llama(system: &str, processor: &str, has_nvidia: bool) -> Option<(&'static str, Vec<Source>)> {
    let engine = |folder, files: &[(&str, &'static str, u64)]| {
        let files = files.iter().map(|&(name, sha256, bytes)| {
            source(LLAMA, name, sha256, bytes, Place::Folder(folder))
        });
        (folder, files.collect())
    };
    match (system, processor) {
        ("windows", "x86_64") if has_nvidia => Some(engine(
            CUDA,
            &[
                (
                    "llama-b13665-bin-win-cuda-13.5-x64.zip",
                    "41102be790b0ea5c574b076d26a7ae59d4277e9ea25c43042842c22e00178c00",
                    241_011_812,
                ),
                (
                    "cudart-llama-bin-win-cuda-13.5-x64.zip",
                    "c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba",
                    426_314_199,
                ),
            ],
        )),
        // Runs on any other card, and on the processor when there is none.
        ("windows", "x86_64") => Some(engine(
            "llama-b13665-vulkan",
            &[(
                "llama-b13665-bin-win-vulkan-x64.zip",
                "c34fe372c6ff1917e379fdc6a6a1577e1fd833064efb4731f43ce807aa79ebd0",
                31_157_494,
            )],
        )),
        ("macos", "aarch64") => Some(engine(
            "llama-b13665-macos",
            &[(
                "llama-b13665-bin-macos-arm64.tar.gz",
                "14bbc8c4fb70ce519b6c3b6483284b8b55bf2faafe376ef278155960573b4fb7",
                17_904_872,
            )],
        )),
        _ => None,
    }
}

fn voice(system: &str, processor: &str, has_nvidia: bool) -> Option<Helper> {
    let (folder, engine) = llama(system, processor, has_nvidia)?;
    let models = [
        source(
            VOX,
            VOX_MODEL,
            "b09cd3afab454f23922632fd474aa0d5d667e128e8bf36e81e77ec7e71fac64b",
            1_565_764_064,
            Place::File(VOX_MODEL),
        ),
        source(
            VOX,
            VOX_SOUND,
            "2d0be367461d11e12a8544487491936a8f1d61d70d5313bb25dd50a4693be2ee",
            2_007_741_504,
            Place::File(VOX_SOUND),
        ),
    ];
    Some(Helper {
        job: Job::Voice,
        sources: engine.into_iter().chain(models).collect(),
        folder,
        program: "llama-server",
        // One sentence at a time, and none of them is long.
        arguments: &[
            "-m",
            "{VoxCPM2-Q8_0.gguf}",
            "-mm",
            "{mmproj-VoxCPM2-BF16.gguf}",
            // Offload all supported layers on the client, using CUDA, Vulkan or Metal.
            "-ngl",
            "99",
            "-np",
            "1",
            "-c",
            "8192",
        ],
        key_name: "LLAMA_API_KEY",
        vram_mb: 4_500,
    })
}

fn hearing(system: &str, processor: &str) -> Option<Helper> {
    let (folder, name, sha256, bytes) = match (system, processor) {
        ("windows", "x86_64") => (
            "crispasr-0.8.61-cpu",
            "crispasr-windows-x86_64-cpu.zip",
            "35dcb2920a5b0f8f2f9c4f70245baa3ba02b3ad67658e6415273898bb9ae7dee",
            10_057_571,
        ),
        ("macos", "aarch64") => (
            "crispasr-0.8.61-macos",
            "crispasr-macos-arm64.tar.gz",
            "d01952d298a0e9f865b0bb73fb83996acc9e54119445e6582405fdc6068f3e5e",
            19_436_865,
        ),
        _ => return None,
    };
    Some(Helper {
        job: Job::Hearing,
        sources: vec![
            source(CRISP, name, sha256, bytes, Place::Folder(folder)),
            source(
                COHERE,
                COHERE_MODEL,
                "190d17c4cc5eb57cea55d4b8dae41ec1c033c6f7e8a7bd1efcd526d0cc4e9037",
                504_498_240,
                Place::File(COHERE_MODEL),
            ),
        ],
        folder,
        program: "crispasr",
        arguments: &["--server", "-m", "{cohere-transcribe-2-nano-q8_0.gguf}"],
        key_name: "CRISPASR_API_KEYS",
        vram_mb: 0,
    })
}

/// On the processor, which is quick enough for a few sentences and leaves the
/// graphics card to the models that talk.
fn memory(system: &str, processor: &str) -> Option<Helper> {
    let (folder, name, sha256, bytes) = match (system, processor) {
        ("windows", "x86_64") => (
            "llama-b13665-cpu",
            "llama-b13665-bin-win-cpu-x64.zip",
            "9a0ff002897762f7b34addbd3db21062c21d794197024d5fc8156325374348be",
            27_763_191,
        ),
        ("macos", "aarch64") => (
            "llama-b13665-macos-memory",
            "llama-b13665-bin-macos-arm64.tar.gz",
            "14bbc8c4fb70ce519b6c3b6483284b8b55bf2faafe376ef278155960573b4fb7",
            17_904_872,
        ),
        _ => return None,
    };
    Some(Helper {
        job: Job::Memory,
        sources: vec![
            source(LLAMA, name, sha256, bytes, Place::Folder(folder)),
            source(
                ARCTIC,
                ARCTIC_MODEL,
                "0be8320ecb0fb6e205f0a1419ce3d468834bc44d02cbfda5fd171b3681b12597",
                634_554_752,
                Place::File(ARCTIC_MODEL),
            ),
        ],
        folder,
        program: "llama-server",
        // A text has to fit into one batch as a whole.
        arguments: &[
            "-m",
            "{snowflake-arctic-embed-l-v2.0-q8_0.gguf}",
            "--embeddings",
            "--pooling",
            "cls",
            "-ngl",
            "0",
            "-np",
            "1",
            "-c",
            "2048",
            "-b",
            "2048",
            "-ub",
            "2048",
        ],
        key_name: "LLAMA_API_KEY",
        vram_mb: 0,
    })
}

fn vision(system: &str, processor: &str, has_nvidia: bool) -> Option<Helper> {
    const QWEN: &str = "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/resolve/1cd86afb9a95c410a6038ab3b40d8b578c892266";
    let (runtime, mut sources) = llama(system, processor, has_nvidia)?;
    // The runtime may be removed while speech is running. Give vision its own
    // directory and receipts, like the CPU memory helper.
    let folder = match runtime {
        CUDA => "vision-b13665-cuda",
        "llama-b13665-vulkan" => "vision-b13665-vulkan",
        _ => "vision-b13665-macos",
    };
    for item in &mut sources {
        item.place = Place::Folder(folder);
    }
    let model = "Qwen3VL-4B-Instruct-Q4_K_M.gguf";
    let projector = "mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf";
    sources.push(source(
        QWEN,
        model,
        "66358cb18bb6b3b1b6675aa412c7a88ef01d228f481184d13668e5201c730a0a",
        2_497_281_664,
        Place::File(model),
    ));
    sources.push(source(
        QWEN,
        projector,
        "30ba2c7dd3127a4561b6cba9d13d0f711c91bdb38742e2f56d73c8cb596bd06d",
        453_974_304,
        Place::File(projector),
    ));
    Some(Helper {
        job: Job::Vision,
        sources,
        folder,
        program: "llama-server",
        arguments: &[
            "-m",
            "{Qwen3VL-4B-Instruct-Q4_K_M.gguf}",
            "-mm",
            "{mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf}",
            "-ngl",
            "99",
            "-np",
            "1",
            "-c",
            "4096",
            "--no-webui",
            "--reasoning",
            "off",
            "--no-cache-prompt",
            "-t",
            "4",
        ],
        key_name: "LLAMA_API_KEY",
        vram_mb: 4700,
    })
}

impl Helper {
    /// `None` where there is none to offer.
    pub fn for_this_computer(job: Job) -> Option<Self> {
        let (system, processor) = (std::env::consts::OS, std::env::consts::ARCH);
        match job {
            Job::Vision => {
                let cached =
                    default_folder().is_some_and(|dir| dir.join("vision-b13665-cuda").exists());
                vision(system, processor, cached || nvidia_memory().is_some())
            }
            Job::Voice => {
                // The driver may still be starting; what was fetched is right.
                let has_cuda = || default_folder().is_some_and(|folder| folder.join(CUDA).exists());
                voice(system, processor, nvidia_memory().is_some() || has_cuda())
            }
            Job::Hearing => hearing(system, processor),
            Job::Memory => memory(system, processor),
        }
    }

    pub fn bytes(&self) -> u64 {
        self.sources.iter().map(|source| source.bytes).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_offered_is_pinned_and_used() {
        let offered = [
            vision("windows", "x86_64", true),
            vision("windows", "x86_64", false),
            vision("macos", "aarch64", false),
            voice("windows", "x86_64", true),
            voice("windows", "x86_64", false),
            voice("macos", "aarch64", false),
            hearing("windows", "x86_64"),
            hearing("macos", "aarch64"),
            memory("windows", "x86_64"),
            memory("macos", "aarch64"),
        ];
        for helper in offered.map(Option::unwrap) {
            for source in &helper.sources {
                assert!(source.url.starts_with("https://"));
                assert_eq!(source.sha256.len(), 64);
                match &source.place {
                    Place::Folder(folder) => assert_eq!(*folder, helper.folder),
                    Place::File(name) => {
                        assert!(helper.arguments.contains(&format!("{{{name}}}").as_str()));
                    }
                }
            }
        }
        assert_eq!(voice("linux", "x86_64", true), None);
    }
}
