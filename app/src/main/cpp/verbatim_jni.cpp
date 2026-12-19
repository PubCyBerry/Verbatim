// JNI bridge between dev.verbatim.demo.engine.Native and transcribe.cpp.
//
// Two handle types cross the boundary as jlong:
//   AsrHandle  one loaded ASR model + one session (any transcribe.cpp ASR GGUF)
//   VadHandle  one loaded VAD model + one streaming session (Silero VAD GGUF)
//
// Each handle is used by one thread at a time. The only call that may arrive
// from another thread is asrSetAbort, which flips an atomic the run thread polls.

#include <jni.h>

#include <android/log.h>

#include <atomic>
#include <cstring>
#include <string>
#include <vector>

#include "transcribe.h"
#include "transcribe/vad.h"

#define LOG_TAG "verbatim-native"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)

namespace {

struct AsrHandle {
    transcribe_session * session = nullptr;
    std::atomic<bool>    abort{ false };
    int                  n_threads      = 0;
    bool                 supports_style = false;
};

struct VadHandle {
    transcribe_model *       model   = nullptr;
    transcribe_vad_session * session = nullptr;
    int                      frame_samples = 0;
    std::vector<float>       scratch;
};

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
// ASR
// ---------------------------------------------------------------------------

JNIEXPORT jlong JNICALL Java_dev_verbatim_demo_engine_Native_asrOpen(JNIEnv * env,
                                                                     jobject,
                                                                     jstring jpath,
                                                                     jint    n_threads) {
    const std::string path = to_string(env, jpath);

    transcribe_model_load_params lp;
    transcribe_model_load_params_init(&lp);
    lp.backend = TRANSCRIBE_BACKEND_CPU;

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
    h->n_threads      = sp.n_threads;
    h->supports_style =
        transcribe_model_supports(transcribe_get_model(h->session), TRANSCRIBE_FEATURE_TRANSCRIPT_STYLE);
    transcribe_set_abort_callback(h->session, abort_cb, h);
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

JNIEXPORT jboolean JNICALL Java_dev_verbatim_demo_engine_Native_asrSupportsStyle(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    if (h == nullptr) {
        return JNI_FALSE;
    }
    return h->supports_style ? JNI_TRUE : JNI_FALSE;
}

// Returns the transcribe_status of the run. Text and timings stay on the
// session until the next run and are read with asrText / asrTimings.
JNIEXPORT jint JNICALL Java_dev_verbatim_demo_engine_Native_asrRun(JNIEnv *    env,
                                                                   jobject,
                                                                   jlong       handle,
                                                                   jfloatArray jpcm,
                                                                   jint        n_samples,
                                                                   jstring     jlanguage,
                                                                   jboolean    clean) {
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
    rp.timestamps = TRANSCRIBE_TIMESTAMPS_NONE;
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

JNIEXPORT jbyteArray JNICALL Java_dev_verbatim_demo_engine_Native_asrText(JNIEnv * env, jobject, jlong handle) {
    auto * h = reinterpret_cast<AsrHandle *>(handle);
    return to_bytes(env, h != nullptr ? transcribe_full_text(h->session) : "");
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

    auto *            h  = new VadHandle();
    transcribe_status st = transcribe_model_load_file(path.c_str(), nullptr, &h->model);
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

}  // extern "C"
