#include "qwen_npu.h"

#include <algorithm>
#include <cstring>

namespace verbatim::npu {

std::unique_ptr<QwenEncoder> QwenEncoder::load(const std::string & dir, std::string & err) {
    std::unique_ptr<QwenEncoder> e(new QwenEncoder());
    e->graph_ = Graph::load(dir + "/encoder_0.bin", err);
    if (e->graph_ == nullptr) {
        return nullptr;
    }
    e->mel_     = e->graph_->input("mel");
    e->mask_    = e->graph_->input("mask");
    e->enc_out_ = e->graph_->output("enc_out");
    // mel [1, 1, n_mels, frames]; mask [1, 1, 1, tokens]; enc_out [1, tokens, width].
    const bool shapes = e->mel_ != nullptr && e->mel_->dims.size() == 4 && e->mel_->dims[0] == 1 && e->mel_->dims[1] == 1 &&
                        e->mask_ != nullptr && e->enc_out_ != nullptr && e->enc_out_->dims.size() == 3 &&
                        e->enc_out_->dims[0] == 1 && e->mask_->elements == e->enc_out_->dims[1];
    if (!shapes) {
        err = "not a Qwen3-ASR encoder: unexpected inputs or outputs";
        return nullptr;
    }
    e->n_mels_     = static_cast<int>(e->mel_->dims[2]);
    e->mel_frames_ = static_cast<int>(e->mel_->dims[3]);
    e->frames_     = static_cast<int>(e->enc_out_->dims[1]);
    e->d_out_      = static_cast<int>(e->enc_out_->dims[2]);
    e->scratch_.resize(std::max(e->mel_->elements, e->enc_out_->elements));
    return e;
}

int QwenEncoder::encode(void *        user_data,
                        const float * mel,
                        int           n_mels,
                        int           n_mel_frames,
                        int           n_frames,
                        float *       enc_out,
                        int           d_out) {
    auto * e = static_cast<QwenEncoder *>(user_data);
    if (e == nullptr || n_mels != e->n_mels_ || d_out != e->d_out_) {
        return -1;
    }
    if (n_mel_frames > e->mel_frames_ || n_frames > e->frames_) {
        return 1;
    }
    // Both sides keep the mel as [n_mels][frames]; the graph's rows are longer, zero after the audio.
    std::fill_n(e->scratch_.begin(), e->mel_->elements, 0.0f);
    for (int m = 0; m < n_mels; ++m) {
        std::memcpy(e->scratch_.data() + static_cast<size_t>(m) * e->mel_frames_, mel + static_cast<size_t>(m) * n_mel_frames,
                    static_cast<size_t>(n_mel_frames) * sizeof(float));
    }
    if (!e->mel_->set_f32(e->scratch_.data(), e->mel_->elements)) {
        return -1;
    }
    // 1 for the audio's tokens, 0 after.
    std::fill_n(e->scratch_.begin(), e->mask_->elements, 0.0f);
    std::fill_n(e->scratch_.begin(), n_frames, 1.0f);
    if (!e->mask_->set_f32(e->scratch_.data(), e->mask_->elements)) {
        return -1;
    }
    std::string err;
    if (!e->graph_->run(err)) {
        return -2;
    }
    if (!e->enc_out_->get_f32(e->scratch_.data(), e->enc_out_->elements)) {
        return -1;
    }
    std::memcpy(enc_out, e->scratch_.data(), static_cast<size_t>(n_frames) * static_cast<size_t>(d_out) * sizeof(float));
    return 0;
}

}  // namespace verbatim::npu
