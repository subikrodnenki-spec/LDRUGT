/// Умная модель. Работает на видеокарте любой марки через Vulkan.
pub const SMART: Offer = Offer {
    name: "gemma-4-e4b",
    version: "it-q4_0",
    license: "Apache-2.0",
    source: "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF",
    plain: &[("model.gguf", RemoteFile {
        url: "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/8903cb408c7df39cde2ed15fac397e6d7be92951/gemma-4-E4B-it-Q4_0.gguf",
        sha256: "a555b900214b477d8880e7832e0b8925e139b0159640036b09fe472b6f2097f2",
        size_bytes: 4_590_807_392,
    })],
    engine: &[RemoteFile {
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13628/llama-b13628-bin-win-vulkan-x64.zip",
        sha256: "e94bddff37fe73a67144f0ca30cc2a1bef09570b92a3e525bbbcb9650c560f34",
        size_bytes: 31_140_479,
    }],
};

/// Программа, которая запускает ту же модель через CUDA. На картах NVIDIA она
/// примерно в полтора раза быстрее, чем через Vulkan.
pub const BOOSTER: Offer = Offer {
    name: "llama-cuda",
    version: "b13628",
    license: "MIT, библиотеки CUDA по лицензии NVIDIA",
    source: "https://github.com/ggml-org/llama.cpp",
    plain: &[],
    engine: &[
        RemoteFile {
            url: "https://github.com/ggml-org/llama.cpp/releases/download/b13628/llama-b13628-bin-win-cuda-13.5-x64.zip",
            sha256: "89f85cfd3e41ed8801e620b65605200d0747371c38f5d78905aa44d14dab52a6",
            size_bytes: 239_898_806,
        },
        RemoteFile {
            url: "https://github.com/ggml-org/llama.cpp/releases/download/b13628/cudart-llama-bin-win-cuda-13.5-x64.zip",
            sha256: "c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba",
            size_bytes: 426_314_199,
        },
    ],
};

/// Быстрая модель OPUS-MT. Файлы те же, что получаются из исходной модели
/// скриптом `scripts/prepare-model.py`: суммы сверены.
pub const FAST: Offer = Offer {
    name: "opus-mt-en-ru",
    version: "bb09c99d-int8",
    license: "Apache-2.0",
    source: "https://huggingface.co/Helsinki-NLP/opus-mt-en-ru",
    plain: &[
        ("config.json", RemoteFile {
            url: "https://huggingface.co/sankity/opus-mt-en-ru-ct2-int8/resolve/f415671a45be9453962e7c03d64a9c4c837c41d3/config.json",
            sha256: "8aea4e5df7a25e824bdeb73b97f969c56ef13e1cd6ff74cd64f886311099daa8",
            size_bytes: 287,
        }),
        ("model.bin", RemoteFile {
            url: "https://huggingface.co/sankity/opus-mt-en-ru-ct2-int8/resolve/f415671a45be9453962e7c03d64a9c4c837c41d3/model.bin",
            sha256: "f5ae1da30bcb61e877c549be8fb5a434193893eb97509ccd0b954465f9a8f80c",
            size_bytes: 78_276_475,
        }),
        ("shared_vocabulary.json", RemoteFile {
            url: "https://huggingface.co/sankity/opus-mt-en-ru-ct2-int8/resolve/f415671a45be9453962e7c03d64a9c4c837c41d3/shared_vocabulary.json",
            sha256: "bf1812383ed402163a2ed1b553e175e7db96a54ed68b6c15566018fdf945ed99",
            size_bytes: 2_300_269,
        }),
        ("source.spm", RemoteFile {
            url: "https://huggingface.co/sankity/opus-mt-en-ru-ct2-int8/resolve/f415671a45be9453962e7c03d64a9c4c837c41d3/source.spm",
            sha256: "16bebef1389a0b8ab452772c4e35b9e605e5713f8ac7baa71ca701394eaa086d",
            size_bytes: 802_781,
        }),
        ("target.spm", RemoteFile {
            url: "https://huggingface.co/sankity/opus-mt-en-ru-ct2-int8/resolve/f415671a45be9453962e7c03d64a9c4c837c41d3/target.spm",
            sha256: "745998e51ba5b058e38b7ac7765c25c43ed5c1c39cc92b27163b9b2e323c9d7c",
            size_bytes: 1_080_169,
        }),
    ],
    engine: &[],
};
