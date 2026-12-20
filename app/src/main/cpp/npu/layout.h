// Tensor layout conversions between the NPU graphs and transcribe.cpp.
// Header-only and free of QNN, so the PC tests use the same code as the app.

#pragma once

#include <algorithm>
#include <cstddef>
#include <cstring>

namespace verbatim::npu {

// src[rows][cols] -> dst[cols][rows], in blocks that stay inside the cache.
inline void transpose(const float * src, float * dst, int rows, int cols) {
    constexpr int kBlock = 32;
    for (int r0 = 0; r0 < rows; r0 += kBlock) {
        const int r1 = std::min(r0 + kBlock, rows);
        for (int c0 = 0; c0 < cols; c0 += kBlock) {
            const int c1 = std::min(c0 + kBlock, cols);
            for (int r = r0; r < r1; ++r) {
                const float * s = src + static_cast<size_t>(r) * cols;
                for (int c = c0; c < c1; ++c) {
                    dst[static_cast<size_t>(c) * rows + r] = s[c];
                }
            }
        }
    }
}

// Whisper cross-attention keys as the Qualcomm AI Hub encoder emits them,
// [n_heads, 1, head_dim, n_frames], to transcribe.cpp's [n_frames, n_heads * head_dim].
inline void whisper_keys_to_rows(const float * src, float * dst, int n_heads, int head_dim, int n_frames) {
    transpose(src, dst, n_heads * head_dim, n_frames);
}

// Whisper cross-attention values, [n_heads, 1, n_frames, head_dim], to the same row layout.
inline void whisper_values_to_rows(const float * src, float * dst, int n_heads, int head_dim, int n_frames) {
    const size_t d_model = static_cast<size_t>(n_heads) * head_dim;
    for (int h = 0; h < n_heads; ++h) {
        const float * s = src + static_cast<size_t>(h) * n_frames * head_dim;
        for (int t = 0; t < n_frames; ++t) {
            std::memcpy(dst + static_cast<size_t>(t) * d_model + static_cast<size_t>(h) * head_dim,
                        s + static_cast<size_t>(t) * head_dim, static_cast<size_t>(head_dim) * sizeof(float));
        }
    }
}

}  // namespace verbatim::npu
