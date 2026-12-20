#include "cohere_npu.h"

#include "layout.h"

#include <algorithm>
#include <cstring>

#include <sys/stat.h>

namespace verbatim::npu {

namespace {

bool file_exists(const std::string & path) {
    struct stat st {};
    return stat(path.c_str(), &st) == 0 && S_ISREG(st.st_mode);
}

// 1 for the first `valid` frames, 0 after.
bool fill_mask(Tensor * mask, int valid, std::vector<float> & scratch) {
    std::fill_n(scratch.begin(), mask->elements, 0.0f);
    std::fill_n(scratch.begin(), std::min<size_t>(mask->elements, static_cast<size_t>(valid)), 1.0f);
    return mask->set_f32(scratch.data(), mask->elements);
}

}  // namespace

std::unique_ptr<CohereEncoder> CohereEncoder::load(const std::string & dir, std::string & err) {
    std::unique_ptr<CohereEncoder> e(new CohereEncoder());
    for (int i = 0;; ++i) {
        const std::string path = dir + "/encoder_" + std::to_string(i) + ".bin";
        if (!file_exists(path)) {
            break;
        }
        auto g = Graph::load(path, err);
        if (g == nullptr) {
            return nullptr;
        }
        e->parts_.push_back(std::move(g));
    }
    if (e->parts_.empty()) {
        err = "no encoder_0.bin in " + dir;
        return nullptr;
    }
    Graph & first = *e->parts_.front();
    Graph & last  = *e->parts_.back();
    e->mel_       = first.input("mel");
    e->masks_[0]  = first.input("mask0");
    e->masks_[1]  = first.input("mask1");
    e->enc_dec_   = last.output("enc_dec");
    for (auto & g : e->parts_) {
        if (Tensor * t = g->output("ctc_hidden")) {
            e->ctc_hidden_ = t;
        }
        if (Tensor * t = g->output("wbh_hidden")) {
            e->wbh_hidden_ = t;
        }
        if (g->input("mask2") == nullptr) {
            err = "not a Cohere Transcribe 2 encoder: a part has no mask2 input";
            return nullptr;
        }
    }
    // mel [1, 1, frames, n_mels]; enc_dec, ctc_hidden, wbh_hidden [1, frames, width].
    const bool shapes = e->mel_ != nullptr && e->mel_->dims.size() == 4 && e->mel_->dims[0] == 1 &&
                        e->mel_->dims[1] == 1 && e->masks_[0] != nullptr && e->masks_[1] != nullptr &&
                        e->enc_dec_ != nullptr && e->enc_dec_->dims.size() == 3 && e->ctc_hidden_ != nullptr &&
                        e->ctc_hidden_->dims.size() == 3 && e->wbh_hidden_ != nullptr &&
                        e->wbh_hidden_->dims == e->ctc_hidden_->dims &&
                        e->ctc_hidden_->dims[1] == e->enc_dec_->dims[1];
    if (!shapes) {
        err = "not a Cohere Transcribe 2 encoder: unexpected inputs or outputs";
        return nullptr;
    }
    for (size_t i = 0; i + 1 < e->parts_.size(); ++i) {
        const Tensor * out = e->parts_[i]->output("hidden_out");
        const Tensor * in  = e->parts_[i + 1]->input("hidden_in");
        if (out == nullptr || in == nullptr || out->data.size() != in->data.size()) {
            err = "encoder parts " + std::to_string(i) + " and " + std::to_string(i + 1) + " do not connect";
            return nullptr;
        }
    }
    e->mel_frames_ = static_cast<int>(e->mel_->dims[2]);
    e->n_mels_     = static_cast<int>(e->mel_->dims[3]);
    e->frames_     = static_cast<int>(e->enc_dec_->dims[1]);
    e->d_dec_      = static_cast<int>(e->enc_dec_->dims[2]);
    e->d_enc_      = static_cast<int>(e->ctc_hidden_->dims[2]);
    e->scratch_.resize(std::max({ e->mel_->elements, e->enc_dec_->elements, e->ctc_hidden_->elements }));
    return e;
}

bool CohereEncoder::copy_rows(Tensor * from, float * to, int n_frames, int width) {
    if (!from->get_f32(scratch_.data(), from->elements)) {
        return false;
    }
    std::memcpy(to, scratch_.data(), static_cast<size_t>(n_frames) * static_cast<size_t>(width) * sizeof(float));
    return true;
}

int CohereEncoder::encode(void *        user_data,
                          const float * mel,
                          int           n_mels,
                          int           n_mel_frames,
                          int           n_mel_valid,
                          int           n_frames,
                          float *       enc_dec,
                          int           d_dec,
                          float *       ctc_hidden,
                          float *       wbh_hidden,
                          int           d_enc) {
    auto * e = static_cast<CohereEncoder *>(user_data);
    if (e == nullptr || n_mels != e->n_mels_ || d_dec != e->d_dec_ || d_enc != e->d_enc_) {
        return -1;
    }
    if (n_mel_frames > e->mel_frames_ || n_frames > e->frames_) {
        return 1;
    }
    // The library's mel is [n_mels][frames]; the graph wants [frames][n_mels], zero after the audio.
    std::fill_n(e->scratch_.begin(), e->mel_->elements, 0.0f);
    transpose(mel, e->scratch_.data(), n_mels, n_mel_frames);
    if (!e->mel_->set_f32(e->scratch_.data(), e->mel_->elements)) {
        return -1;
    }
    // Valid frames after each stride-2 convolution (kernel 3, padding 1).
    int valid = n_mel_valid;
    for (int stage = 0; stage < 3; ++stage) {
        valid = (valid - 1) / 2 + 1;
        if (stage < 2) {
            if (!fill_mask(e->masks_[stage], valid, e->scratch_)) {
                return -1;
            }
        } else {
            for (auto & g : e->parts_) {
                if (!fill_mask(g->input("mask2"), valid, e->scratch_)) {
                    return -1;
                }
            }
        }
    }
    std::string err;
    for (size_t i = 0; i < e->parts_.size(); ++i) {
        if (i > 0) {
            e->parts_[i]->input("hidden_in")->data = e->parts_[i - 1]->output("hidden_out")->data;
        }
        if (!e->parts_[i]->run(err)) {
            return -2;
        }
    }
    if (!e->copy_rows(e->enc_dec_, enc_dec, n_frames, d_dec) ||
        (ctc_hidden != nullptr && !e->copy_rows(e->ctc_hidden_, ctc_hidden, n_frames, d_enc)) ||
        (wbh_hidden != nullptr && !e->copy_rows(e->wbh_hidden_, wbh_hidden, n_frames, d_enc))) {
        return -1;
    }
    return 0;
}

}  // namespace verbatim::npu
