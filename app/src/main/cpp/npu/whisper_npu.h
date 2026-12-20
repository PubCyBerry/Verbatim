// Whisper encoder on the NPU.
//
// Wraps the encoder context binary Qualcomm AI Hub publishes for Whisper
// (graph input `input_features`, outputs `k_cache_cross_<l>` and
// `v_cache_cross_<l>`: the decoder's cross-attention keys and values). The
// decoder stays in transcribe.cpp, which takes those through
// transcribe_whisper_set_cross_kv_source.

#pragma once

#include "qnn_runner.h"

#include <memory>
#include <string>
#include <vector>

namespace verbatim::npu {

class WhisperEncoder {
  public:
    static std::unique_ptr<WhisperEncoder> load(const std::string & path, std::string & err);

    // Matches transcribe_whisper_cross_kv_fn; `user_data` is the WhisperEncoder.
    static int cross_kv(void *        user_data,
                        const float * mel,
                        int           n_mels,
                        int           n_frames,
                        float *       k,
                        float *       v,
                        int           n_layers,
                        int           n_enc_frames,
                        int           d_model);

    // NPU time of the last window, without the layout conversions.
    double last_run_ms() const { return graph_->last_run_ms(); }

  private:
    WhisperEncoder() = default;

    std::unique_ptr<Graph> graph_;
    Tensor *               mel_ = nullptr;
    std::vector<Tensor *>  keys_;
    std::vector<Tensor *>  values_;
    std::vector<float>     scratch_;
    int                    n_mels_     = 0;
    int                    n_frames_   = 0;
    int                    n_heads_    = 0;
    int                    head_dim_   = 0;
    int                    enc_frames_ = 0;
};

}  // namespace verbatim::npu
