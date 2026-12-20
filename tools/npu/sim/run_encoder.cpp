// Runs the app's NPU encoders (app/src/main/cpp/npu/whisper_npu, cohere_npu, qwen_npu)
// outside the app, on the PC's HTP simulator, and writes what they hand to
// transcribe.cpp. The app's own code does the layout conversions, so this
// checks them without a phone.
//
//   run_encoder whisper <encoder.bin> <mel.raw> <out_dir> [n_layers n_enc_frames d_model]
//   run_encoder cohere  <dir>         <mel.raw> <out_dir> <d_enc> <d_dec>
//   run_encoder qwen    <dir>         <mel.raw> <out_dir> <d_out>
//
// mel.raw is float32 [n_mels][frames], n_mels = 128.
//   whisper writes k.raw and v.raw, [layer][frame][d_model].
//   cohere  writes enc_dec.raw [frame][d_dec], ctc_hidden.raw and wbh_hidden.raw [frame][d_enc].
//   qwen    writes enc_out.raw [token][d_out], the tokens the audio has.

#include "cohere_npu.h"
#include "layout.h"
#include "qwen_npu.h"
#include "whisper_npu.h"

#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <string>
#include <vector>

using namespace verbatim::npu;

namespace {

constexpr int k_n_mels = 128;

bool read_file(const std::string & path, std::vector<float> & out) {
    std::ifstream f(path, std::ios::binary | std::ios::ate);
    if (!f) {
        return false;
    }
    out.resize(static_cast<size_t>(f.tellg()) / sizeof(float));
    f.seekg(0);
    return static_cast<bool>(f.read(reinterpret_cast<char *>(out.data()), static_cast<std::streamsize>(out.size() * sizeof(float))));
}

bool write_file(const std::string & path, const std::vector<float> & data) {
    std::ofstream f(path, std::ios::binary);
    return static_cast<bool>(f.write(reinterpret_cast<const char *>(data.data()), static_cast<std::streamsize>(data.size() * sizeof(float))));
}

int run_whisper(const std::string & path, const std::vector<float> & planes, const std::string & out, int n_layers, int frames, int d) {
    std::string err;
    auto        enc = WhisperEncoder::load(path, err);
    if (enc == nullptr) {
        std::fprintf(stderr, "load: %s\n", err.c_str());
        return 1;
    }
    // transcribe.cpp hands Whisper's mel over frame by frame.
    const int          n_frames = static_cast<int>(planes.size()) / k_n_mels;
    std::vector<float> mel(planes.size());
    transpose(planes.data(), mel.data(), k_n_mels, n_frames);
    std::vector<float> k(static_cast<size_t>(n_layers) * frames * d), v(k.size());
    const int          rc = WhisperEncoder::cross_kv(enc.get(), mel.data(), k_n_mels, n_frames, k.data(), v.data(), n_layers, frames, d);
    std::printf("cross_kv: %d, NPU %.1f ms\n", rc, enc->last_run_ms());
    return rc != 0 || !write_file(out + "/k.raw", k) || !write_file(out + "/v.raw", v);
}

int run_cohere(const std::string & dir, const std::vector<float> & mel, const std::string & out, int d_enc, int d_dec) {
    std::string err;
    auto        enc = CohereEncoder::load(dir, err);
    if (enc == nullptr) {
        std::fprintf(stderr, "load: %s\n", err.c_str());
        return 1;
    }
    const int n_mel_frames = static_cast<int>(mel.size()) / k_n_mels;
    int       n_frames     = n_mel_frames - 1;
    for (int stage = 0; stage < 3; ++stage) {
        n_frames = (n_frames - 1) / 2 + 1;
    }
    std::vector<float> enc_dec(static_cast<size_t>(n_frames) * d_dec);
    std::vector<float> ctc(static_cast<size_t>(n_frames) * d_enc), wbh(ctc.size());
    const int          rc = CohereEncoder::encode(enc.get(), mel.data(), k_n_mels, n_mel_frames, n_mel_frames - 1, n_frames,
                                                  enc_dec.data(), d_dec, ctc.data(), wbh.data(), d_enc);
    std::printf("encode: %d (%d mel frames of at most %d, %d encoder frames)\n", rc, n_mel_frames - 1, enc->max_mel_frames(), n_frames);
    return rc != 0 || !write_file(out + "/enc_dec.raw", enc_dec) || !write_file(out + "/ctc_hidden.raw", ctc) ||
           !write_file(out + "/wbh_hidden.raw", wbh);
}

int run_qwen(const std::string & dir, const std::vector<float> & mel, const std::string & out, int d_out) {
    std::string err;
    auto        enc = QwenEncoder::load(dir, err);
    if (enc == nullptr) {
        std::fprintf(stderr, "load: %s\n", err.c_str());
        return 1;
    }
    // transcribe.cpp's compute_encoder_timing: 100 mel frames a chunk, three stride-2 convolutions on each.
    constexpr int k_chunk      = 100;
    const auto    after_cnn    = [](int n) { return (((n + 1) / 2 + 1) / 2 + 1) / 2; };
    const int     n_mel_frames = static_cast<int>(mel.size()) / k_n_mels;
    const int     n_chunks     = (n_mel_frames + k_chunk - 1) / k_chunk;
    const int     n_frames     = (n_chunks - 1) * after_cnn(k_chunk) + after_cnn(n_mel_frames - (n_chunks - 1) * k_chunk);
    std::vector<float> enc_out(static_cast<size_t>(n_frames) * d_out);
    const int          rc = QwenEncoder::encode(enc.get(), mel.data(), k_n_mels, n_mel_frames, n_frames, enc_out.data(), d_out);
    std::printf("encode: %d (%d mel frames of at most %d, %d tokens)\n", rc, n_mel_frames, enc->max_mel_frames(), n_frames);
    return rc != 0 || !write_file(out + "/enc_out.raw", enc_out);
}

}  // namespace

int main(int argc, char ** argv) {
    if (argc < 5) {
        std::fprintf(stderr, "usage: run_encoder whisper|cohere|qwen <encoder> <mel.raw> <out_dir> ...\n");
        return 2;
    }
    const std::string  kind = argv[1];
    std::vector<float> mel;
    if (!read_file(argv[3], mel) || mel.empty() || mel.size() % k_n_mels != 0) {
        std::fprintf(stderr, "cannot read %s\n", argv[3]);
        return 1;
    }
    if (const char * dir = std::getenv("QNN_LIBRARY_DIR")) {
        set_library_dir(dir);
    }
    if (kind == "whisper") {
        // Whisper large-v3-turbo.
        const int n_layers = argc > 5 ? std::atoi(argv[5]) : 4;
        const int frames   = argc > 6 ? std::atoi(argv[6]) : 1500;
        const int d        = argc > 7 ? std::atoi(argv[7]) : 1280;
        return run_whisper(argv[2], mel, argv[4], n_layers, frames, d);
    }
    if (kind == "cohere" && argc >= 7) {
        return run_cohere(argv[2], mel, argv[4], std::atoi(argv[5]), std::atoi(argv[6]));
    }
    if (kind == "qwen" && argc >= 6) {
        return run_qwen(argv[2], mel, argv[4], std::atoi(argv[5]));
    }
    std::fprintf(stderr, "unknown arguments\n");
    return 2;
}
