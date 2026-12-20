#include "whisper_npu.h"

#include "layout.h"

namespace verbatim::npu {

std::unique_ptr<WhisperEncoder> WhisperEncoder::load(const std::string & path, std::string & err) {
    std::unique_ptr<WhisperEncoder> e(new WhisperEncoder());
    e->graph_ = Graph::load(path, err);
    if (e->graph_ == nullptr) {
        return nullptr;
    }
    Graph & g = *e->graph_;
    e->mel_   = g.input("input_features");
    if (e->mel_ == nullptr || e->mel_->dims.size() != 3 || e->mel_->dims[0] != 1) {
        err = "not a Whisper encoder: no [1, n_mels, n_frames] input named input_features";
        return nullptr;
    }
    e->n_mels_   = static_cast<int>(e->mel_->dims[1]);
    e->n_frames_ = static_cast<int>(e->mel_->dims[2]);
    for (int l = 0;; ++l) {
        Tensor * k = g.output("k_cache_cross_" + std::to_string(l));
        Tensor * v = g.output("v_cache_cross_" + std::to_string(l));
        if (k == nullptr || v == nullptr) {
            break;
        }
        // keys [n_heads, 1, head_dim, frames], values [n_heads, 1, frames, head_dim]
        const bool shapes = k->dims.size() == 4 && v->dims.size() == 4 && k->dims[1] == 1 && v->dims[1] == 1 &&
                            k->dims[0] == v->dims[0] && k->dims[2] == v->dims[3] && k->dims[3] == v->dims[2];
        if (!shapes || (l > 0 && (k->dims != e->keys_[0]->dims || v->dims != e->values_[0]->dims))) {
            err = "unexpected cross-attention cache shape in the Whisper encoder";
            return nullptr;
        }
        e->keys_.push_back(k);
        e->values_.push_back(v);
    }
    if (e->keys_.empty()) {
        err = "not a Whisper encoder: no k_cache_cross_0 / v_cache_cross_0 outputs";
        return nullptr;
    }
    e->n_heads_    = static_cast<int>(e->keys_[0]->dims[0]);
    e->head_dim_   = static_cast<int>(e->keys_[0]->dims[2]);
    e->enc_frames_ = static_cast<int>(e->keys_[0]->dims[3]);
    e->scratch_.resize(std::max(e->mel_->elements, e->keys_[0]->elements));
    return e;
}

int WhisperEncoder::cross_kv(void *        user_data,
                             const float * mel,
                             int           n_mels,
                             int           n_frames,
                             float *       k,
                             float *       v,
                             int           n_layers,
                             int           n_enc_frames,
                             int           d_model) {
    auto * e = static_cast<WhisperEncoder *>(user_data);
    if (e == nullptr || n_mels != e->n_mels_ || n_frames != e->n_frames_ ||
        n_layers != static_cast<int>(e->keys_.size()) || n_enc_frames != e->enc_frames_ ||
        d_model != e->n_heads_ * e->head_dim_) {
        return 1;
    }
    // transcribe.cpp hands the mel frame-major; the graph wants [n_mels, n_frames].
    transpose(mel, e->scratch_.data(), n_frames, n_mels);
    if (!e->mel_->set_f32(e->scratch_.data(), e->mel_->elements)) {
        return 1;
    }
    std::string err;
    if (!e->graph_->run(err)) {
        return 1;
    }
    const size_t per_layer = static_cast<size_t>(n_enc_frames) * static_cast<size_t>(d_model);
    for (int l = 0; l < n_layers; ++l) {
        if (!e->keys_[l]->get_f32(e->scratch_.data(), e->keys_[l]->elements)) {
            return 1;
        }
        whisper_keys_to_rows(e->scratch_.data(), k + l * per_layer, e->n_heads_, e->head_dim_, n_enc_frames);
        if (!e->values_[l]->get_f32(e->scratch_.data(), e->values_[l]->elements)) {
            return 1;
        }
        whisper_values_to_rows(e->scratch_.data(), v + l * per_layer, e->n_heads_, e->head_dim_, n_enc_frames);
    }
    return 0;
}

}  // namespace verbatim::npu
