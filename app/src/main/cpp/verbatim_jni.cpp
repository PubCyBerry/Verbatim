// JNI bridge between dev.verbatim.demo.engine.Native and transcribe.cpp.
//
// Three handle types cross the boundary as jlong:
//   AsrHandle   one loaded ASR model + one session (any transcribe.cpp ASR GGUF)
//   VadHandle   one loaded VAD model + one streaming session (Silero VAD GGUF)
//   DiarHandle  one loaded diarization model + one stream (Nemotron 3 Diarization GGUF)
//
// Each handle is used by one thread at a time. The only call that may arrive
// from another thread is asrSetAbort, which flips an atomic the run thread polls.

#include <jni.h>

#include <android/log.h>

#include <atomic>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

#include "npu/cohere_npu.h"
#include "npu/qnn_runner.h"
#include "npu/qwen_npu.h"
#include "npu/whisper_npu.h"
#include "transcribe.h"
#include "transcribe/cohere_v2.h"
#include "transcribe/diarize.h"
#include "transcribe/nemotron3_diar.h"
#include "transcribe/qwen3_asr.h"
#include "transcribe/vad.h"
#include "transcribe/whisper.h"

#define LOG_TAG "verbatim-native"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)

namespace {

struct AsrHandle {
    transcribe_session * session = nullptr;
    std::atomic<bool>    abort{ false };
    int                  n_threads      = 0;
    bool                 supports_style = false;
    bool                 supports_words = false;
    bool                 can_align      = false;
    // The model's encoder on the NPU, when asrOpen got one. The session calls
    // into it, so it outlives the session.
    std::unique_ptr<verbatim::npu::WhisperEncoder> npu_whisper;
    std::unique_ptr<verbatim::npu::CohereEncoder>  npu_cohere;
    std::unique_ptr<verbatim::npu::QwenEncoder>    npu_qwen;
};

struct VadHandle {
    transcribe_model *       model   = nullptr;
    transcribe_vad_session * session = nullptr;
    int                      frame_samples = 0;
    std::vector<float>       scratch;
};

struct DiarHandle {
    transcribe_model *           model        = nullptr;
    transcribe_diarize_session * session      = nullptr;
    int                          max_speakers = 0;
    // Samples fed since the stream began: where the next segment starts on the
    // stream's timeline.
    int64_t            fed = 0;
    std::vector<float> scratch;
};

// Silence fed after each segment. stream_sync runs whole encoder frames and
// the mel frontend holds back half a window, so without it the last 100 ms of
// a segment would be labelled together with the next one.
constexpr int k_diar_pad_samples = 16000 / 5;

// Starts the stream over: no speakers known, the next one is number 1.
transcribe_status diar_begin(DiarHandle * h) {
    // Every segment is run with stream_sync, so the preset's chunk length does
    // not matter. This one keeps the least context next to the speaker cache,
    // which makes a step the cheapest.
    transcribe_nemotron3_diar_diarize_ext ext;
    transcribe_nemotron3_diar_diarize_ext_init(&ext);
    ext.preset = TRANSCRIBE_NEMOTRON3_DIAR_PRESET_VERY_HIGH_LATENCY;
    transcribe_diarize_params dp;
    transcribe_diarize_params_init(&dp);
    dp.family = &ext.ext;
    h->fed    = 0;
    return transcribe_diarize_stream_begin(h->session, &dp);
}

bool abort_cb(void * user_data) {
    return static_cast<AsrHandle *>(user_data)->abort.load(std::memory_order_relaxed);
}

void log_cb(transcribe_log_level level, const char * msg, void *) {
    if (msg == nullptr || level == TRANSCRIBE_LOG_LEVEL_DEBUG) {
        return;
    }
    int prio = ANDROID_LOG_INFO;
    if (level == TRANSCRIBE_LOG_LEVEL_WARN) {
        prio = ANDROID_LOG_WARN;
    } else if (level == TRANSCRIBE_LOG_LEVEL_ERROR) {
        prio = ANDROID_LOG_ERROR;
    }
    __android_log_write(prio, "transcribe.cpp", msg);
}

void throw_state(JNIEnv * env, const std::string & what) {
    jclass cls = env->FindClass("java/lang/IllegalStateException");
    if (cls != nullptr) {
        env->ThrowNew(cls, what.c_str());
    }
}

// Text crosses as raw UTF-8 bytes: NewStringUTF expects Modified UTF-8 and
// mangles characters outside the BMP.
jbyteArray to_bytes(JNIEnv * env, const char * s) {
    if (s == nullptr) {
        s = "";
    }
    const jsize n   = static_cast<jsize>(std::strlen(s));
    jbyteArray  arr = env->NewByteArray(n);
    if (arr != nullptr && n > 0) {
        env->SetByteArrayRegion(arr, 0, n, reinterpret_cast<const jbyte *>(s));
    }
    return arr;
}

std::string to_string(JNIEnv * env, jstring s) {
    if (s == nullptr) {
        return {};
    }
    const char * c = env->GetStringUTFChars(s, nullptr);
    std::string  out(c != nullptr ? c : "");
    if (c != nullptr) {
        env->ReleaseStringUTFChars(s, c);
    }
    return out;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *, void *) {
    transcribe_log_set(log_cb, nullptr);
    LOGI("transcribe.cpp %s (%s)", transcribe_version(), transcribe_version_commit());
    return JNI_VERSION_1_6;
}

JNIEXPORT jstring JNICALL Java_dev_verbatim_demo_engine_Native_version(JNIEnv * env, jobject) {
    return env->NewStringUTF(transcribe_version());
}

JNIEXPORT jstring JNICALL Java_dev_verbatim_demo_engine_Native_statusString(JNIEnv * env, jobject, jint status) {
    return env->NewStringUTF(transcribe_status_string(status));
}

// ---------------------------------------------------------------------------
// Compute devices
// ---------------------------------------------------------------------------

// Fixes which backends may register, then registers them. Registering a GPU
// backend runs driver code, so the caller leaves out a backend after a run
// that died while doing it. Must be the first call into the library; the mask
// cannot change later in the same process. OpenCL is the one backend the
// library files under "other".
JNIEXPORT jint JNICALL Java_dev_verbatim_demo_engine_Native_initBackends(JNIEnv *,
                                                                          jobject,
                                                                          jboolean allow_vulkan,
                                                                          jboolean allow_opencl) {
    transcribe_backend_init_params p;
    transcribe_backend_init_params_init(&p);
    p.allowed_backends = TRANSCRIBE_BACKEND_MASK_CPU;
    if (allow_vulkan == JNI_TRUE) {
        p.allowed_backends |= TRANSCRIBE_BACKEND_MASK_VULKAN;
    }
    if (allow_opencl == JNI_TRUE) {
        p.allowed_backends |= TRANSCRIBE_BACKEND_MASK_OTHER;
    }
    return transcribe_init_backends_ex(&p);
}

// One string per registered device: "index\tkind\tname\tdescription\ttype\tmemory_total".
// type is the transcribe_device_type value (0 CPU, 1 GPU, 2 IGPU, 3 ACCEL).
JNIEXPORT jobjectArray JNICALL Java_dev_verbatim_demo_engine_Native_devices(JNIEnv * env, jobject) {
    const int    n      = transcribe_device_count();
    jclass       string = env->FindClass("java/lang/String");
    jobjectArray out    = env->NewObjectArray(n > 0 ? n : 0, string, nullptr);
    if (out == nullptr) {
        return nullptr;
    }
    for (int i = 0; i < n; ++i) {
        transcribe_device_info info;
        transcribe_device_info_init(&info);
        if (transcribe_device_get_info(transcribe_device_get(i), &info) != TRANSCRIBE_OK) {
            continue;
        }
        std::string row = std::to_string(i);
        row += '\t';
        row += info.kind != nullptr ? info.kind : "";
        row += '\t';
        row += info.name != nullptr ? info.name : "";
        row += '\t';
        row += info.description != nullptr ? info.description : "";
        row += '\t';
        row += std::to_string(static_cast<int>(info.device_type));
        row += '\t';
        row += std::to_string(static_cast<unsigned long long>(info.memory_total));
        jstring js = env->NewStringUTF(row.c_str());
        env->SetObjectArrayElement(out, i, js);
        env->DeleteLocalRef(js);
    }
    return out;
}

// ---------------------------------------------------------------------------
// NPU
// ---------------------------------------------------------------------------

// Loads the QNN libraries from `library_dir` (the app's native library
// directory) and creates the HTP backend. Returns a one-line description of
// the NPU; throws with the reason on a device that has none QNN can use.
JNIEXPORT jstring JNICALL Java_dev_verbatim_demo_engine_Native_npuProbe(JNIEnv * env, jobject, jstring jlibrary_dir) {
    verbatim::npu::set_library_dir(to_string(env, jlibrary_dir));
    std::string why;
    if (!verbatim::npu::available(why)) {
        throw_state(env, why);
        return nullptr;
    }
    return env->NewStringUTF(verbatim::npu::describe().c_str());
}

// ---------------------------------------------------------------------------
// ASR
// ---------------------------------------------------------------------------

// `jnpu_dir` (may be null) is a directory with the model's encoder compiled for
// the NPU: encoder.bin for Whisper, encoder_0.bin .. for Cohere Transcribe 2,
// encoder_0.bin for Qwen3-ASR.
// With it the model itself loads on the CPU and runs everything but the encoder.
JNIEXPORT jlong JNICALL Java_dev_verbatim_demo_engine_Native_asrOpen(JNIEnv * env,
                                                                     jobject,
                                                                     jstring jpath,
                                                                     jint    n_threads,
                                                                     jint    device_index,
                                                                     jstring jnpu_dir) {
    const std::string path    = to_string(env, jpath);
    const std::string npu_dir = to_string(env, jnpu_dir);

    // device_index < 0 is strict CPU. Otherwise the model goes on that exact
    // device, with the CPU as the fallback for ops the device does not run.
    transcribe_model_load_params lp;
    transcribe_model_load_params_init(&lp);
    if (device_index < 0 || !npu_dir.empty()) {
        lp.backend = TRANSCRIBE_BACKEND_CPU;
    } else {
        lp.backend = TRANSCRIBE_BACKEND_AUTO;
        lp.device  = transcribe_device_get(device_index);
        if (lp.device == nullptr) {
            throw_state(env, "compute device " + std::to_string(device_index) + " is not registered");
            return 0;
        }
    }

    transcribe_session_params sp;
    transcribe_session_params_init(&sp);
    sp.n_threads = n_threads > 0 ? n_threads : 0;

    auto *                  h  = new AsrHandle();
    const transcribe_status st = transcribe_open(path.c_str(), &lp, &sp, &h->session);
    if (st != TRANSCRIBE_OK || h->session == nullptr) {
        delete h;
        throw_state(env, std::string("transcribe_open failed: ") + transcribe_status_string(st));
        return 0;
    }
    const transcribe_model * model = transcribe_get_model(h->session);
    h->n_threads                   = sp.n_threads;
    h->supports_style              = transcribe_model_supports(model, TRANSCRIBE_FEATURE_TRANSCRIPT_STYLE);
    transcribe_capabilities caps;
    transcribe_capabilities_init(&caps);
    if (transcribe_model_get_capabilities(model, &caps) == TRANSCRIBE_OK) {
        h->supports_words = caps.max_timestamp_kind == TRANSCRIBE_TIMESTAMPS_WORD ||
                            caps.max_timestamp_kind == TRANSCRIBE_TIMESTAMPS_TOKEN;
    }
    // Forced alignment of someone else's transcript is a Cohere Transcribe 2 feature.
    const char * arch = transcribe_model_arch_string(model);
    h->can_align      = std::strcmp(arch, "cohere_v2") == 0 && h->supports_words;
    transcribe_set_abort_callback(h->session, abort_cb, h);

    if (!npu_dir.empty()) {
        std::string err;
        if (std::strcmp(arch, "whisper") == 0) {
            h->npu_whisper = verbatim::npu::WhisperEncoder::load(npu_dir + "/encoder.bin", err);
            if (h->npu_whisper != nullptr &&
                transcribe_whisper_set_cross_kv_source(h->session, verbatim::npu::WhisperEncoder::cross_kv,
                                                       h->npu_whisper.get()) != TRANSCRIBE_OK) {
                err = "the session does not take an external Whisper encoder";
            }
        } else if (std::strcmp(arch, "cohere_v2") == 0) {
            h->npu_cohere = verbatim::npu::CohereEncoder::load(npu_dir, err);
            if (h->npu_cohere != nullptr &&
                transcribe_cohere_v2_set_encoder(h->session, verbatim::npu::CohereEncoder::encode,
                                                 h->npu_cohere.get()) != TRANSCRIBE_OK) {
                err = "the session does not take an external Cohere Transcribe 2 encoder";
            }
        } else if (std::strcmp(arch, "qwen3_asr") == 0) {
            h->npu_qwen = verbatim::npu::QwenEncoder::load(npu_dir, err);
            if (h->npu_qwen != nullptr &&
                transcribe_qwen3_asr_set_encoder(h->session, verbatim::npu::QwenEncoder::encode, h->npu_qwen.get()) !=
                        TRANSCRIBE_OK) {
                err = "the session does not take an external Qwen3-ASR encoder";
            }
        } else {
            err = std::string("no NPU encoder for the ") + arch + " family";
        }
        if (err.empty() && h->npu_whisper == nullptr && h->npu_cohere == nullptr && h->npu_qwen == nullptr) {
            err = "could not load " + npu_dir;
        }
        if (!err.empty()) {
            transcribe_session_free(h->session);
            delete h;
            throw_state(env, "NPU encoder: " + err);
            return 0;
        }
        LOGI("NPU encoder loaded from %s (%s)", npu_dir.c_str(), verbatim::npu::describe().c_str());
    }
    return reinterpret_cast<jlong>(h);
}

JNIEXPORT jstring JNICALL Java_dev_verbatim_demo_engine_Native_asrDescribe(JNIEnv * env, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h == nullptr) {
        return env->NewStringUTF("");
    }
    const transcribe_model * m = transcribe_get_model(h->session);
    std::string              s = transcribe_model_arch_string(m);
    s += " / ";
    s += transcribe_model_variant_string(m);
    s += " / ";
    s += transcribe_model_backend(m);
    return env->NewStringUTF(s.c_str());
}

// The backend the model actually landed on: "cpu", "vulkan", ...
JNIEXPORT jstring JNICALL Java_dev_verbatim_demo_engine_Native_asrBackend(JNIEnv * env, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    return env->NewStringUTF(h != nullptr ? transcribe_model_backend(transcribe_get_model(h->session)) : "");
}

JNIEXPORT jboolean JNICALL Java_dev_verbatim_demo_engine_Native_asrSupportsStyle(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h == nullptr) {
        return JNI_FALSE;
    }
    return h->supports_style ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_dev_verbatim_demo_engine_Native_asrSupportsWords(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    return h != nullptr && h->supports_words ? JNI_TRUE : JNI_FALSE;
}

// Returns the transcribe_status of the run. Text, word times and timings stay
// on the session until the next run and are read with asrText / asrWord* /
// asrTimings. `words` asks for word timestamps; it is ignored for a model
// that has none.
JNIEXPORT jint JNICALL Java_dev_verbatim_demo_engine_Native_asrRun(JNIEnv *    env,
                                                                   jobject,
                                                                   jlong       handle,
                                                                   jfloatArray jpcm,
                                                                   jint        n_samples,
                                                                   jstring     jlanguage,
                                                                   jboolean    clean,
                                                                   jboolean    words) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h == nullptr || jpcm == nullptr) {
        return TRANSCRIBE_ERR_INVALID_ARG;
    }
    if (n_samples <= 0 || n_samples > env->GetArrayLength(jpcm)) {
        return TRANSCRIBE_ERR_INVALID_ARG;
    }
    const std::string language = to_string(env, jlanguage);

    transcribe_run_params rp;
    transcribe_run_params_init(&rp);
    rp.task       = TRANSCRIBE_TASK_TRANSCRIBE;
    rp.timestamps = words == JNI_TRUE && h->supports_words ? TRANSCRIBE_TIMESTAMPS_WORD : TRANSCRIBE_TIMESTAMPS_NONE;
    rp.language   = language.empty() ? nullptr : language.c_str();
    // Only Cohere Transcribe 2 has transcript styles. Other families keep the
    // default so the library does not warn on every run.
    if (h->supports_style) {
        rp.transcript_style =
            clean == JNI_TRUE ? TRANSCRIBE_TRANSCRIPT_STYLE_CLEAN : TRANSCRIBE_TRANSCRIPT_STYLE_VERBATIM;
    }

    jfloat * pcm = env->GetFloatArrayElements(jpcm, nullptr);
    if (pcm == nullptr) {
        return TRANSCRIBE_ERR_OOM;
    }
    const transcribe_status st = transcribe_run(h->session, pcm, n_samples, &rp);
    env->ReleaseFloatArrayElements(jpcm, pcm, JNI_ABORT);
    return st;
}

JNIEXPORT jboolean JNICALL Java_dev_verbatim_demo_engine_Native_asrCanAlign(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    return h != nullptr && h->can_align ? JNI_TRUE : JNI_FALSE;
}

// Word timestamps for a transcript another model wrote: runs the encoder on
// the audio and aligns `text` (UTF-8) to it without decoding. The words are
// read with asrWordTimes / asrWordTexts, like after asrRun.
JNIEXPORT jint JNICALL Java_dev_verbatim_demo_engine_Native_asrAlign(JNIEnv *    env,
                                                                     jobject,
                                                                     jlong       handle,
                                                                     jfloatArray jpcm,
                                                                     jint        n_samples,
                                                                     jstring     jlanguage,
                                                                     jbyteArray  jtext) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h == nullptr || !h->can_align || jpcm == nullptr || jtext == nullptr) {
        return TRANSCRIBE_ERR_INVALID_ARG;
    }
    if (n_samples <= 0 || n_samples > env->GetArrayLength(jpcm)) {
        return TRANSCRIBE_ERR_INVALID_ARG;
    }
    const std::string language = to_string(env, jlanguage);
    std::string       text(static_cast<size_t>(env->GetArrayLength(jtext)), '\0');
    if (!text.empty()) {
        env->GetByteArrayRegion(jtext, 0, static_cast<jsize>(text.size()), reinterpret_cast<jbyte *>(&text[0]));
    }

    transcribe_status st = transcribe_cohere_v2_set_align_text(h->session, text.c_str());
    if (st != TRANSCRIBE_OK) {
        return st;
    }
    transcribe_run_params rp;
    transcribe_run_params_init(&rp);
    rp.task       = TRANSCRIBE_TASK_TRANSCRIBE;
    rp.timestamps = TRANSCRIBE_TIMESTAMPS_WORD;
    rp.language   = language.empty() ? nullptr : language.c_str();

    jfloat * pcm = env->GetFloatArrayElements(jpcm, nullptr);
    if (pcm == nullptr) {
        return TRANSCRIBE_ERR_OOM;
    }
    st = transcribe_run(h->session, pcm, n_samples, &rp);
    env->ReleaseFloatArrayElements(jpcm, pcm, JNI_ABORT);
    return st;
}

JNIEXPORT jbyteArray JNICALL Java_dev_verbatim_demo_engine_Native_asrText(JNIEnv * env, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    return to_bytes(env, h != nullptr ? transcribe_full_text(h->session) : "");
}

// [t0_ms, t1_ms] per word of the last run, relative to the start of its audio.
JNIEXPORT jlongArray JNICALL Java_dev_verbatim_demo_engine_Native_asrWordTimes(JNIEnv * env, jobject, jlong handle) {
    auto *             h = reinterpret_cast<AsrHandle *>(handle);
    const int          n = h != nullptr ? transcribe_n_words(h->session) : 0;
    std::vector<jlong> times;
    times.reserve(static_cast<size_t>(n > 0 ? n : 0) * 2);
    for (int i = 0; i < n; ++i) {
        transcribe_word w;
        transcribe_word_init(&w);
        if (transcribe_get_word(h->session, i, &w) != TRANSCRIBE_OK || w.text == nullptr) {
            continue;
        }
        times.push_back(w.t0_ms);
        times.push_back(w.t1_ms);
    }
    jlongArray arr = env->NewLongArray(static_cast<jsize>(times.size()));
    if (arr != nullptr && !times.empty()) {
        env->SetLongArrayRegion(arr, 0, static_cast<jsize>(times.size()), times.data());
    }
    return arr;
}

// The words of the last run as UTF-8, one per line, in the order of asrWordTimes.
JNIEXPORT jbyteArray JNICALL Java_dev_verbatim_demo_engine_Native_asrWordTexts(JNIEnv * env, jobject, jlong handle) {
    auto *      h = reinterpret_cast<AsrHandle *>(handle);
    const int   n = h != nullptr ? transcribe_n_words(h->session) : 0;
    std::string joined;
    for (int i = 0; i < n; ++i) {
        transcribe_word w;
        transcribe_word_init(&w);
        if (transcribe_get_word(h->session, i, &w) != TRANSCRIBE_OK || w.text == nullptr) {
            continue;
        }
        for (const char * c = w.text; *c != '\0'; ++c) {
            joined += *c == '\n' ? ' ' : *c;
        }
        joined += '\n';
    }
    return to_bytes(env, joined.c_str());
}

// [load_ms, mel_ms, encode_ms, decode_ms]
JNIEXPORT jfloatArray JNICALL Java_dev_verbatim_demo_engine_Native_asrTimings(JNIEnv * env, jobject, jlong handle) {
    auto *      h      = reinterpret_cast<AsrHandle *>(handle);
    jfloat      out[4] = { 0, 0, 0, 0 };
    jfloatArray arr    = env->NewFloatArray(4);
    if (h != nullptr) {
        transcribe_timings t;
        transcribe_timings_init(&t);
        if (transcribe_get_timings(h->session, &t) == TRANSCRIBE_OK) {
            out[0] = t.load_ms;
            out[1] = t.mel_ms;
            out[2] = t.encode_ms;
            out[3] = t.decode_ms;
        }
    }
    if (arr != nullptr) {
        env->SetFloatArrayRegion(arr, 0, 4, out);
    }
    return arr;
}

// The one ASR entry point that is safe to call while asrRun is in flight.
JNIEXPORT void JNICALL Java_dev_verbatim_demo_engine_Native_asrSetAbort(JNIEnv *, jobject, jlong handle, jboolean v) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h != nullptr) {
        h->abort.store(v == JNI_TRUE, std::memory_order_relaxed);
    }
}

JNIEXPORT void JNICALL Java_dev_verbatim_demo_engine_Native_asrClose(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h == nullptr) {
        return;
    }
    transcribe_session_free(h->session);
    delete h;
}

// ---------------------------------------------------------------------------
// VAD
// ---------------------------------------------------------------------------

JNIEXPORT jlong JNICALL Java_dev_verbatim_demo_engine_Native_vadOpen(JNIEnv * env, jobject, jstring jpath) {
    const std::string path = to_string(env, jpath);

    // The VAD runs on every 32 ms frame, so it stays on the CPU whatever the
    // ASR model uses. The default request (AUTO) would pick a GPU.
    transcribe_model_load_params lp;
    transcribe_model_load_params_init(&lp);
    lp.backend = TRANSCRIBE_BACKEND_CPU;

    auto *            h  = new VadHandle();
    transcribe_status st = transcribe_model_load_file(path.c_str(), &lp, &h->model);
    if (st != TRANSCRIBE_OK) {
        delete h;
        throw_state(env, std::string("VAD model load failed: ") + transcribe_status_string(st));
        return 0;
    }

    transcribe_vad_info info;
    transcribe_vad_info_init(&info);
    st = transcribe_vad_get_info(h->model, &info);
    if (st == TRANSCRIBE_OK) {
        transcribe_vad_session_params vsp;
        transcribe_vad_session_params_init(&vsp);
        vsp.n_threads = 1;
        st            = transcribe_vad_session_init(h->model, &vsp, &h->session);
    }
    if (st != TRANSCRIBE_OK) {
        transcribe_model_free(h->model);
        delete h;
        throw_state(env, std::string("VAD session init failed: ") + transcribe_status_string(st));
        return 0;
    }
    h->frame_samples = info.frame_samples;
    return reinterpret_cast<jlong>(h);
}

JNIEXPORT jint JNICALL Java_dev_verbatim_demo_engine_Native_vadFrameSamples(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<VadHandle *>(handle);
    return h != nullptr ? h->frame_samples : 0;
}

// Feeds n_samples and returns one speech probability per frame completed by
// this call (possibly none). Incomplete frames stay buffered in the session.
JNIEXPORT jfloatArray JNICALL Java_dev_verbatim_demo_engine_Native_vadFeed(JNIEnv *    env,
                                                                           jobject,
                                                                           jlong       handle,
                                                                           jfloatArray jpcm,
                                                                           jint        n_samples) {
    auto * h = reinterpret_cast<VadHandle *>(handle);
    if (h == nullptr || jpcm == nullptr || n_samples < 0 || n_samples > env->GetArrayLength(jpcm)) {
        throw_state(env, "vadFeed: invalid argument");
        return nullptr;
    }
    h->scratch.resize(static_cast<size_t>(n_samples));
    if (n_samples > 0) {
        env->GetFloatArrayRegion(jpcm, 0, n_samples, h->scratch.data());
    }
    const transcribe_status st = transcribe_vad_stream_feed(h->session, h->scratch.data(), n_samples);
    if (st != TRANSCRIBE_OK) {
        throw_state(env, std::string("vad feed failed: ") + transcribe_status_string(st));
        return nullptr;
    }
    transcribe_vad_result r;
    transcribe_vad_result_init(&r);
    int n_probs = 0;
    if (transcribe_vad_get_result(h->session, &r) == TRANSCRIBE_OK) {
        n_probs = r.n_probs;
    }
    jfloatArray out = env->NewFloatArray(n_probs);
    if (out != nullptr && n_probs > 0) {
        const float * probs = transcribe_vad_probs(h->session);
        if (probs != nullptr) {
            env->SetFloatArrayRegion(out, 0, n_probs, probs);
        }
    }
    return out;
}

JNIEXPORT void JNICALL Java_dev_verbatim_demo_engine_Native_vadReset(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<VadHandle *>(handle);
    if (h != nullptr) {
        transcribe_vad_stream_reset(h->session);
    }
}

JNIEXPORT void JNICALL Java_dev_verbatim_demo_engine_Native_vadClose(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<VadHandle *>(handle);
    if (h == nullptr) {
        return;
    }
    transcribe_vad_session_free(h->session);
    transcribe_model_free(h->model);
    delete h;
}

// ---------------------------------------------------------------------------
// Speaker diarization
// ---------------------------------------------------------------------------

JNIEXPORT jlong JNICALL Java_dev_verbatim_demo_engine_Native_diarOpen(JNIEnv * env, jobject, jstring jpath, jint threads) {
    const std::string path = to_string(env, jpath);

    // Runs next to the ASR model and after it, one step per segment: the CPU.
    transcribe_model_load_params lp;
    transcribe_model_load_params_init(&lp);
    lp.backend = TRANSCRIBE_BACKEND_CPU;

    auto *            h  = new DiarHandle();
    transcribe_status st = transcribe_model_load_file(path.c_str(), &lp, &h->model);
    if (st != TRANSCRIBE_OK) {
        delete h;
        throw_state(env, std::string("diarization model load failed: ") + transcribe_status_string(st));
        return 0;
    }

    transcribe_diarize_info info;
    transcribe_diarize_info_init(&info);
    st = transcribe_diarize_get_info(h->model, &info);
    if (st == TRANSCRIBE_OK) {
        transcribe_diarize_session_params sp;
        transcribe_diarize_session_params_init(&sp);
        sp.n_threads = threads;
        st           = transcribe_diarize_session_init(h->model, &sp, &h->session);
    }
    if (st == TRANSCRIBE_OK) {
        st = diar_begin(h);
    }
    if (st != TRANSCRIBE_OK) {
        transcribe_diarize_session_free(h->session);
        transcribe_model_free(h->model);
        delete h;
        throw_state(env, std::string("diarization session init failed: ") + transcribe_status_string(st));
        return 0;
    }
    h->max_speakers = info.max_speakers;
    return reinterpret_cast<jlong>(h);
}

JNIEXPORT jint JNICALL Java_dev_verbatim_demo_engine_Native_diarMaxSpeakers(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<DiarHandle *>(handle);
    return h != nullptr ? h->max_speakers : 0;
}

// Adds one segment to the stream, runs the model on it and returns who spoke
// in it as [t0_ms, t1_ms, speaker] triples, times counted from the start of
// the segment. Segments go in the order they were spoken: the model
// remembers the speakers of the earlier ones.
JNIEXPORT jlongArray JNICALL Java_dev_verbatim_demo_engine_Native_diarSegment(JNIEnv *    env,
                                                                              jobject,
                                                                              jlong       handle,
                                                                              jfloatArray jpcm,
                                                                              jint        n_samples) {
    auto * h = reinterpret_cast<DiarHandle *>(handle);
    if (h == nullptr || jpcm == nullptr || n_samples <= 0 || n_samples > env->GetArrayLength(jpcm)) {
        throw_state(env, "diarSegment: invalid argument");
        return nullptr;
    }
    h->scratch.assign(static_cast<size_t>(n_samples) + k_diar_pad_samples, 0.0f);
    env->GetFloatArrayRegion(jpcm, 0, n_samples, h->scratch.data());

    transcribe_status st = transcribe_diarize_stream_feed(h->session, h->scratch.data(), static_cast<int>(h->scratch.size()));
    if (st == TRANSCRIBE_OK) {
        st = transcribe_diarize_stream_sync(h->session);
    }
    if (st != TRANSCRIBE_OK) {
        // A failed step ends the stream. Begin a new one so later segments
        // still get speakers; their numbers start over.
        diar_begin(h);
        throw_state(env, std::string("diarization failed: ") + transcribe_status_string(st));
        return nullptr;
    }

    const int64_t t0 = h->fed * 1000 / 16000;
    const int64_t t1 = (h->fed + n_samples) * 1000 / 16000;
    h->fed += static_cast<int64_t>(h->scratch.size());

    std::vector<jlong> out;
    const int          n = transcribe_diarize_n_segments(h->session);
    for (int i = 0; i < n; ++i) {
        transcribe_speaker_segment s;
        transcribe_speaker_segment_init(&s);
        if (transcribe_diarize_get_segment(h->session, i, &s) != TRANSCRIBE_OK || s.speaker_id <= 0) {
            continue;
        }
        const int64_t a = s.t0_ms > t0 ? s.t0_ms : t0;
        const int64_t b = s.t1_ms < t1 ? s.t1_ms : t1;
        if (b > a) {
            out.push_back(a - t0);
            out.push_back(b - t0);
            out.push_back(s.speaker_id);
        }
    }
    jlongArray arr = env->NewLongArray(static_cast<jsize>(out.size()));
    if (arr != nullptr && !out.empty()) {
        env->SetLongArrayRegion(arr, 0, static_cast<jsize>(out.size()), out.data());
    }
    return arr;
}

// Forgets the speakers: the next segment's first speaker is number 1 again.
JNIEXPORT void JNICALL Java_dev_verbatim_demo_engine_Native_diarReset(JNIEnv * env, jobject, jlong handle) {
    auto * h = reinterpret_cast<DiarHandle *>(handle);
    if (h == nullptr) {
        return;
    }
    const transcribe_status st = diar_begin(h);
    if (st != TRANSCRIBE_OK) {
        throw_state(env, std::string("diarization reset failed: ") + transcribe_status_string(st));
    }
}

JNIEXPORT void JNICALL Java_dev_verbatim_demo_engine_Native_diarClose(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<DiarHandle *>(handle);
    if (h == nullptr) {
        return;
    }
    transcribe_diarize_session_free(h->session);
    transcribe_model_free(h->model);
    delete h;
}

}  // extern "C"
