// Cohere Transcribe 2 encoder on the NPU.
//
// Runs the context binaries tools/npu/convert_cohere.sh makes from the model's
// GGUF: encoder_0.bin, and encoder_1.bin .. when the encoder is split into
// parts. Each graph takes audio up to a fixed length; shorter audio is padded
// and masked. The decoder and the word-timestamp heads stay in transcribe.cpp,
// which calls `encode` through transcribe_cohere_v2_set_encoder.

#pragma once

#include "qnn_runner.h"

#include <memory>
#include <string>
#include <vector>

namespace verbatim::npu {

class CohereEncoder {
  public:
    // `dir` holds encoder_0.bin, encoder_1.bin, ...
    static std::unique_ptr<CohereEncoder> load(const std::string & dir, std::string & err);

    // Matches transcribe_cohere_v2_encoder_fn; `user_data` is the CohereEncoder.
    // Declines (returns 1) audio longer than the graph takes.
    static int encode(void *        user_data,
                      const float * mel,
                      int           n_mels,
                      int           n_mel_frames,
                      int           n_mel_valid,
                      int           n_frames,
                      float *       enc_dec,
                      int           d_dec,
                      float *       ctc_hidden,
                      float *       wbh_hidden,
                      int           d_enc);

    // The longest audio the graph takes, in mel frames (10 ms each).
    int max_mel_frames() const { return mel_frames_ - 1; }

  private:
    CohereEncoder() = default;

    bool copy_rows(Tensor * from, float * to, int n_frames, int width);

    std::vector<std::unique_ptr<Graph>> parts_;
    Tensor *                            mel_        = nullptr;
    Tensor *                            masks_[2]   = { nullptr, nullptr };
    Tensor *                            enc_dec_    = nullptr;
    Tensor *                            ctc_hidden_ = nullptr;
    Tensor *                            wbh_hidden_ = nullptr;
    std::vector<float>                  scratch_;
    int                                 n_mels_     = 0;
    int                                 mel_frames_ = 0;  // T0
    int                                 frames_     = 0;  // T3
    int                                 d_enc_      = 0;
    int                                 d_dec_      = 0;
};

}  // namespace verbatim::npu
