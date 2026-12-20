// Qwen3-ASR audio encoder on the NPU.
//
// Runs the context binary tools/npu/convert.ps1 makes from the model's GGUF,
// encoder_0.bin. The graph takes audio up to a fixed length; shorter audio is
// padded and masked. The language model stays in transcribe.cpp, which calls
// `encode` through transcribe_qwen3_asr_set_encoder.

#pragma once

#include "qnn_runner.h"

#include <memory>
#include <string>
#include <vector>

namespace verbatim::npu {

class QwenEncoder {
  public:
    // `dir` holds encoder_0.bin.
    static std::unique_ptr<QwenEncoder> load(const std::string & dir, std::string & err);

    // Matches transcribe_qwen3_asr_encoder_fn; `user_data` is the QwenEncoder.
    // Declines (returns 1) audio longer than the graph takes.
    static int encode(void *        user_data,
                      const float * mel,
                      int           n_mels,
                      int           n_mel_frames,
                      int           n_frames,
                      float *       enc_out,
                      int           d_out);

    // The longest audio the graph takes, in mel frames (10 ms each).
    int max_mel_frames() const { return mel_frames_; }

  private:
    QwenEncoder() = default;

    std::unique_ptr<Graph> graph_;
    Tensor *               mel_     = nullptr;
    Tensor *               mask_    = nullptr;
    Tensor *               enc_out_ = nullptr;
    std::vector<float>     scratch_;
    int                    n_mels_     = 0;
    int                    mel_frames_ = 0;
    int                    frames_     = 0;
    int                    d_out_      = 0;
};

}  // namespace verbatim::npu
