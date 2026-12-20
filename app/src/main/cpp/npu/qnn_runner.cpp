#include "qnn_runner.h"

#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#if VERBATIM_HAVE_QNN

#include <chrono>
#include <mutex>

#include <dlfcn.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef __ANDROID__
#include <android/log.h>
#endif

#include "HTP/QnnHtpDevice.h"
#include "HTP/QnnHtpPerfInfrastructure.h"
#include "QnnInterface.h"
#include "System/QnnSystemInterface.h"

namespace verbatim::npu {

namespace {

void logf(bool error, const char * fmt, ...) {
    va_list args;
    va_start(args, fmt);
#ifdef __ANDROID__
    __android_log_vprint(error ? ANDROID_LOG_ERROR : ANDROID_LOG_INFO, "verbatim-npu", fmt, args);
#else
    std::vfprintf(stderr, fmt, args);
    std::fputc('\n', stderr);
    (void) error;
#endif
    va_end(args);
}

// QNN's own messages. Warnings and errors only: at INFO the HTP backend
// prints a line per graph node.
void qnn_log_cb(const char * fmt, QnnLog_Level_t level, uint64_t, va_list args) {
#ifdef __ANDROID__
    const int prio = level == QNN_LOG_LEVEL_ERROR ? ANDROID_LOG_ERROR
                     : level == QNN_LOG_LEVEL_WARN ? ANDROID_LOG_WARN
                                                   : ANDROID_LOG_INFO;
    __android_log_vprint(prio, "qnn", fmt, args);
#else
    (void) level;
    std::vfprintf(stderr, fmt, args);
    std::fputc('\n', stderr);
#endif
}

struct Backend {
    bool        tried = false;
    bool        ok    = false;
    std::string error;
    std::string description;
    std::string library_dir;

    QNN_INTERFACE_VER_TYPE        api{};
    QNN_SYSTEM_INTERFACE_VER_TYPE sys{};
    Qnn_LogHandle_t               log     = nullptr;
    Qnn_BackendHandle_t           backend = nullptr;
    Qnn_DeviceHandle_t            device  = nullptr;

    QnnHtpDevice_PerfInfrastructure_t perf{};
    bool                              has_perf = false;
    uint32_t                          power_id = 0;
};

Backend    g_backend;
std::mutex g_backend_mutex;

std::string error_text(const Backend & b, const char * what, Qnn_ErrorHandle_t err) {
    char head[96];
    std::snprintf(head, sizeof(head), "%s failed (QNN error %llu)", what,
                  static_cast<unsigned long long>(QNN_GET_ERROR_CODE(err)));
    std::string  out = head;
    const char * msg = nullptr;
    if (b.api.errorGetMessage != nullptr && b.api.errorGetMessage(err, &msg) == QNN_SUCCESS && msg != nullptr) {
        out += ": ";
        out += msg;
    }
    return out;
}

// Clock and voltage votes for the NPU. `busy` asks for full speed before a
// run; the release vote afterwards lets the DSP scale back down, since the
// time between two utterances is long compared to one run.
void vote_power(Backend & b, bool busy) {
    if (!b.has_perf || b.perf.setPowerConfig == nullptr) {
        return;
    }
    QnnHtpPerfInfrastructure_PowerConfig_t dcvs;
    std::memset(&dcvs, 0, sizeof(dcvs));
    dcvs.option                     = QNN_HTP_PERF_INFRASTRUCTURE_POWER_CONFIGOPTION_DCVS_V3;
    auto & d                        = dcvs.dcvsV3Config;
    d.contextId                     = b.power_id;
    d.setDcvsEnable                 = 1;
    d.dcvsEnable                    = busy ? 0 : 1;
    d.powerMode                     = busy ? QNN_HTP_PERF_INFRASTRUCTURE_POWERMODE_PERFORMANCE_MODE
                                           : QNN_HTP_PERF_INFRASTRUCTURE_POWERMODE_POWER_SAVER_MODE;
    d.setSleepLatency               = 1;
    d.sleepLatency                  = busy ? 40 : 1000;  // microseconds
    d.setSleepDisable               = 0;
    d.sleepDisable                  = 0;
    const auto lo                   = busy ? DCVS_VOLTAGE_VCORNER_MAX_VOLTAGE_CORNER : DCVS_VOLTAGE_VCORNER_SVS2;
    const auto hi                   = busy ? DCVS_VOLTAGE_VCORNER_MAX_VOLTAGE_CORNER : DCVS_VOLTAGE_VCORNER_SVS;
    d.setBusParams                  = 1;
    d.busVoltageCornerMin           = lo;
    d.busVoltageCornerTarget        = lo;
    d.busVoltageCornerMax           = hi;
    d.setCoreParams                 = 1;
    d.coreVoltageCornerMin          = lo;
    d.coreVoltageCornerTarget       = lo;
    d.coreVoltageCornerMax          = hi;

    // While busy, the CPU side polls for the DSP's answer instead of sleeping
    // until its interrupt.
    QnnHtpPerfInfrastructure_PowerConfig_t poll;
    std::memset(&poll, 0, sizeof(poll));
    poll.option               = QNN_HTP_PERF_INFRASTRUCTURE_POWER_CONFIGOPTION_RPC_POLLING_TIME;
    poll.rpcPollingTimeConfig = busy ? 9999 : 0;  // microseconds

    const QnnHtpPerfInfrastructure_PowerConfig_t * configs[] = { &dcvs, &poll, nullptr };
    if (const auto err = b.perf.setPowerConfig(b.power_id, configs); err != QNN_SUCCESS) {
        logf(true, "setPowerConfig(%s) failed (QNN error %llu)", busy ? "busy" : "idle",
             static_cast<unsigned long long>(QNN_GET_ERROR_CODE(err)));
    }
}

// Picks the interface the library offers for the API version these headers
// describe: same major, minor not older.
template <typename Provider, typename Version>
const Provider * pick_provider(const Provider ** providers, uint32_t n, Version get_version, uint32_t major,
                               uint32_t minor) {
    for (uint32_t i = 0; i < n; ++i) {
        if (providers[i] == nullptr) {
            continue;
        }
        const Qnn_Version_t v = get_version(providers[i]);
        if (v.major == major && v.minor >= minor) {
            return providers[i];
        }
    }
    return nullptr;
}

bool init_backend(Backend & b) {
    if (!b.library_dir.empty()) {
        // The DSP loads libQnnHtp*Skel.so through this path list.
        const std::string path =
            b.library_dir + ";/system/lib/rfsa/adsp;/system/vendor/lib/rfsa/adsp;/vendor/dsp/cdsp;/dsp";
        setenv("ADSP_LIBRARY_PATH", path.c_str(), 1);
    }

    void * lib = dlopen("libQnnHtp.so", RTLD_NOW | RTLD_GLOBAL);
    if (lib == nullptr) {
        b.error = std::string("libQnnHtp.so: ") + dlerror();
        return false;
    }
    void * lib_sys = dlopen("libQnnSystem.so", RTLD_NOW | RTLD_LOCAL);
    if (lib_sys == nullptr) {
        b.error = std::string("libQnnSystem.so: ") + dlerror();
        return false;
    }

    using GetProviders    = Qnn_ErrorHandle_t (*)(const QnnInterface_t ***, uint32_t *);
    using GetSysProviders = Qnn_ErrorHandle_t (*)(const QnnSystemInterface_t ***, uint32_t *);
    auto get_providers    = reinterpret_cast<GetProviders>(dlsym(lib, "QnnInterface_getProviders"));
    auto get_sys          = reinterpret_cast<GetSysProviders>(dlsym(lib_sys, "QnnSystemInterface_getProviders"));
    if (get_providers == nullptr || get_sys == nullptr) {
        b.error = "QNN libraries do not export the interface entry points";
        return false;
    }

    const QnnInterface_t ** providers   = nullptr;
    uint32_t                n_providers = 0;
    if (get_providers(&providers, &n_providers) != QNN_SUCCESS || providers == nullptr) {
        b.error = "QnnInterface_getProviders failed";
        return false;
    }
    const QnnInterface_t * provider = pick_provider(
        providers, n_providers, [](const QnnInterface_t * p) { return p->apiVersion.coreApiVersion; },
        QNN_API_VERSION_MAJOR, QNN_API_VERSION_MINOR);
    if (provider == nullptr) {
        b.error = "libQnnHtp.so is older than the QNN API this app was built for";
        return false;
    }
    b.api = provider->QNN_INTERFACE_VER_NAME;

    const QnnSystemInterface_t ** sys_providers = nullptr;
    uint32_t                      n_sys         = 0;
    if (get_sys(&sys_providers, &n_sys) != QNN_SUCCESS || sys_providers == nullptr) {
        b.error = "QnnSystemInterface_getProviders failed";
        return false;
    }
    const QnnSystemInterface_t * sys_provider = pick_provider(
        sys_providers, n_sys, [](const QnnSystemInterface_t * p) { return p->systemApiVersion; },
        QNN_SYSTEM_API_VERSION_MAJOR, QNN_SYSTEM_API_VERSION_MINOR);
    if (sys_provider == nullptr) {
        b.error = "libQnnSystem.so is older than the QNN API this app was built for";
        return false;
    }
    b.sys = sys_provider->QNN_SYSTEM_INTERFACE_VER_NAME;

    if (b.api.logCreate != nullptr) {
        // Not fatal: the backend works without a logger.
        if (b.api.logCreate(qnn_log_cb, QNN_LOG_LEVEL_WARN, &b.log) != QNN_SUCCESS) {
            b.log = nullptr;
        }
    }
    if (const auto err = b.api.backendCreate(b.log, nullptr, &b.backend); err != QNN_SUCCESS) {
        b.error = error_text(b, "QnnBackend_create", err);
        return false;
    }
    if (b.api.deviceCreate != nullptr) {
        const auto err = b.api.deviceCreate(b.log, nullptr, &b.device);
        if (err != QNN_SUCCESS && QNN_GET_ERROR_CODE(err) != QNN_DEVICE_ERROR_UNSUPPORTED_FEATURE) {
            b.error = error_text(b, "QnnDevice_create", err);
            return false;
        }
    }

    // What the NPU is, for the log and the settings screen.
    unsigned arch = 0, soc = 0;
    if (b.api.deviceGetPlatformInfo != nullptr) {
        const QnnDevice_PlatformInfo_t * info = nullptr;
        if (b.api.deviceGetPlatformInfo(b.log, &info) == QNN_SUCCESS && info != nullptr) {
            if (info->version == QNN_DEVICE_PLATFORM_INFO_VERSION_1 && info->v1.numHwDevices > 0 &&
                info->v1.hwDevices != nullptr) {
                const auto & hw = info->v1.hwDevices[0];
                if (hw.version == QNN_DEVICE_HARDWARE_DEVICE_INFO_VERSION_1 &&
                    hw.v1.deviceInfoExtension != nullptr) {
                    const auto * ext =
                        reinterpret_cast<const QnnHtpDevice_DeviceInfoExtension_t *>(hw.v1.deviceInfoExtension);
                    if (ext->devType == QNN_HTP_DEVICE_TYPE_ON_CHIP) {
                        arch = static_cast<unsigned>(ext->onChipDevice.arch);
                        soc  = static_cast<unsigned>(ext->onChipDevice.socModel);
                    }
                }
            }
            if (b.api.deviceFreePlatformInfo != nullptr) {
                b.api.deviceFreePlatformInfo(b.log, info);
            }
        }
    }
    const char * build = nullptr;
    if (b.api.backendGetBuildId != nullptr) {
        b.api.backendGetBuildId(&build);
    }
    char line[192];
    std::snprintf(line, sizeof(line), "Hexagon HTP v%u, SoC %u, QNN %s", arch, soc, build != nullptr ? build : "?");
    b.description = line;

    // Performance votes are optional: without them the graph still runs, slower.
    if (b.api.deviceGetInfrastructure != nullptr) {
        QnnDevice_Infrastructure_t infra = nullptr;
        if (b.api.deviceGetInfrastructure(&infra) == QNN_SUCCESS && infra != nullptr) {
            const auto * htp = reinterpret_cast<const QnnHtpDevice_Infrastructure_t *>(infra);
            if (htp->infraType == QNN_HTP_DEVICE_INFRASTRUCTURE_TYPE_PERF && htp->perfInfra.createPowerConfigId != nullptr) {
                b.perf = htp->perfInfra;
                if (b.perf.createPowerConfigId(0, 0, &b.power_id) == QNN_SUCCESS) {
                    b.has_perf = true;
                }
            }
        }
    }
    logf(false, "%s, power votes %s", b.description.c_str(), b.has_perf ? "on" : "off");
    return true;
}

Backend * backend_or_null(std::string & why) {
    std::lock_guard<std::mutex> lock(g_backend_mutex);
    Backend &                   b = g_backend;
    if (!b.tried) {
        b.tried = true;
        b.ok    = init_backend(b);
        if (!b.ok) {
            // Expected on devices without a Snapdragon NPU and on ABIs without the QNN libraries.
            logf(false, "NPU unavailable: %s", b.error.c_str());
        }
    }
    if (!b.ok) {
        why = b.error;
        return nullptr;
    }
    return &b;
}

// Bytes per element: the low byte of a QNN data type spells the bit width in
// decimal digits (0x0216 is a 16-bit float).
size_t element_size(Qnn_DataType_t type) {
    const unsigned v    = static_cast<unsigned>(type) & 0xFFu;
    const unsigned bits = (v >> 4) * 10 + (v & 0xFu);
    return bits >= 8 ? bits / 8 : 1;
}

// The two tensor versions share every field the runner reads or writes; v2
// adds fields after them.
#define TENSOR_FIELD(t, f) ((t).version == QNN_TENSOR_VERSION_1 ? (t).v1.f : (t).v2.f)

bool describe_tensor(const Qnn_Tensor_t & src, Tensor & out, std::string & err) {
    if (src.version != QNN_TENSOR_VERSION_1 && src.version != QNN_TENSOR_VERSION_2) {
        err = "unsupported tensor version in the context binary";
        return false;
    }
    const char * name = TENSOR_FIELD(src, name);
    out.name          = name != nullptr ? name : "";
    const uint32_t   rank = TENSOR_FIELD(src, rank);
    const uint32_t * dims = TENSOR_FIELD(src, dimensions);
    out.dims.assign(dims, dims + rank);
    out.elements = 1;
    for (uint32_t d : out.dims) {
        out.elements *= d;
    }
    const Qnn_DataType_t type = TENSOR_FIELD(src, dataType);
    out.elem_size             = element_size(type);
    out.is_f16                = type == QNN_DATATYPE_FLOAT_16;
    out.is_f32                = type == QNN_DATATYPE_FLOAT_32;
    out.data.assign(out.elements * out.elem_size, 0);
    return true;
}

#if defined(__aarch64__)

void f32_to_f16(const float * src, uint8_t * dst, size_t n) {
    auto * out = reinterpret_cast<__fp16 *>(dst);
    for (size_t i = 0; i < n; ++i) {
        out[i] = static_cast<__fp16>(src[i]);
    }
}

void f16_to_f32(const uint8_t * src, float * dst, size_t n) {
    const auto * in = reinterpret_cast<const __fp16 *>(src);
    for (size_t i = 0; i < n; ++i) {
        dst[i] = static_cast<float>(in[i]);
    }
}

#else  // the emulator and the host tests: no half-float instructions assumed

uint16_t half_from_float(float x) {
    uint32_t f;
    std::memcpy(&f, &x, sizeof(f));
    const uint32_t sign = (f >> 16) & 0x8000u;
    const uint32_t bexp = (f >> 23) & 0xFFu;
    uint32_t       man  = f & 0x7FFFFFu;
    if (bexp == 0xFFu) {
        return static_cast<uint16_t>(sign | 0x7C00u | (man != 0 ? 0x200u : 0u));
    }
    const int32_t exp = static_cast<int32_t>(bexp) - 127 + 15;
    if (exp >= 31) {
        return static_cast<uint16_t>(sign | 0x7C00u);
    }
    if (exp <= 0) {
        if (exp < -10) {
            return static_cast<uint16_t>(sign);
        }
        man |= 0x800000u;
        const uint32_t shift   = static_cast<uint32_t>(14 - exp);
        uint32_t       half    = man >> shift;
        const uint32_t rem     = man & ((1u << shift) - 1u);
        const uint32_t halfway = 1u << (shift - 1u);
        if (rem > halfway || (rem == halfway && (half & 1u) != 0)) {
            ++half;
        }
        return static_cast<uint16_t>(sign | half);
    }
    uint32_t       half = (static_cast<uint32_t>(exp) << 10) | (man >> 13);
    const uint32_t rem  = man & 0x1FFFu;
    if (rem > 0x1000u || (rem == 0x1000u && (half & 1u) != 0)) {
        ++half;
    }
    return static_cast<uint16_t>(sign | half);
}

float float_from_half(uint16_t h) {
    const uint32_t sign = (static_cast<uint32_t>(h) & 0x8000u) << 16;
    const uint32_t exp  = (h >> 10) & 0x1Fu;
    uint32_t       man  = h & 0x3FFu;
    uint32_t       f;
    if (exp == 0) {
        if (man == 0) {
            f = sign;
        } else {
            int e = -1;
            do {
                ++e;
                man <<= 1;
            } while ((man & 0x400u) == 0);
            man &= 0x3FFu;
            f = sign | (static_cast<uint32_t>(112 - e) << 23) | (man << 13);
        }
    } else if (exp == 31) {
        f = sign | 0x7F800000u | (man << 13);
    } else {
        f = sign | ((exp + 112u) << 23) | (man << 13);
    }
    float out;
    std::memcpy(&out, &f, sizeof(out));
    return out;
}

void f32_to_f16(const float * src, uint8_t * dst, size_t n) {
    for (size_t i = 0; i < n; ++i) {
        const uint16_t h = half_from_float(src[i]);
        std::memcpy(dst + 2 * i, &h, sizeof(h));
    }
}

void f16_to_f32(const uint8_t * src, float * dst, size_t n) {
    for (size_t i = 0; i < n; ++i) {
        uint16_t h;
        std::memcpy(&h, src + 2 * i, sizeof(h));
        dst[i] = float_from_half(h);
    }
}

#endif

}  // namespace

void set_library_dir(const std::string & dir) {
    std::lock_guard<std::mutex> lock(g_backend_mutex);
    g_backend.library_dir = dir;
}

bool available(std::string & why) {
    return backend_or_null(why) != nullptr;
}

std::string describe() {
    std::lock_guard<std::mutex> lock(g_backend_mutex);
    return g_backend.ok ? g_backend.description : std::string();
}

bool Tensor::set_f32(const float * src, size_t n) {
    if (n != elements) {
        return false;
    }
    if (is_f32) {
        std::memcpy(data.data(), src, n * sizeof(float));
        return true;
    }
    if (is_f16) {
        f32_to_f16(src, data.data(), n);
        return true;
    }
    return false;
}

bool Tensor::get_f32(float * dst, size_t n) const {
    if (n != elements) {
        return false;
    }
    if (is_f32) {
        std::memcpy(dst, data.data(), n * sizeof(float));
        return true;
    }
    if (is_f16) {
        f16_to_f32(data.data(), dst, n);
        return true;
    }
    return false;
}

struct Graph::Impl {
    Backend *                 backend = nullptr;
    Qnn_ContextHandle_t       context = nullptr;
    Qnn_GraphHandle_t         graph   = nullptr;
    std::vector<Qnn_Tensor_t> in;
    std::vector<Qnn_Tensor_t> out;
    // Dimension arrays the Qnn_Tensor_t entries point into.
    std::vector<std::vector<uint32_t>> dims;
};

std::unique_ptr<Graph> Graph::load(const std::string & path, std::string & err) {
    Backend * b = backend_or_null(err);
    if (b == nullptr) {
        return nullptr;
    }

    const int fd = open(path.c_str(), O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        err = "cannot open " + path;
        return nullptr;
    }
    struct stat st {};
    if (fstat(fd, &st) != 0 || st.st_size <= 0) {
        close(fd);
        err = "cannot read " + path;
        return nullptr;
    }
    const size_t size = static_cast<size_t>(st.st_size);
    // Private and writable: QNN's metadata call takes a non-const buffer.
    // Nothing is copied unless a page is actually written.
    void * map = mmap(nullptr, size, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    close(fd);
    if (map == MAP_FAILED) {
        err = "cannot map " + path;
        return nullptr;
    }

    std::unique_ptr<Graph> g(new Graph());
    g->impl_          = std::make_unique<Impl>();
    g->impl_->backend = b;
    bool ok           = false;

    // Graph name and tensor descriptions come from the binary's header.
    QnnSystemContext_Handle_t sys_ctx = nullptr;
    do {
        if (b->sys.systemContextCreate(&sys_ctx) != QNN_SUCCESS) {
            err = "QnnSystemContext_create failed";
            break;
        }
        const QnnSystemContext_BinaryInfo_t * info      = nullptr;
        Qnn_ContextBinarySize_t               info_size = 0;
        if (b->sys.systemContextGetBinaryInfo(sys_ctx, map, size, &info, &info_size) != QNN_SUCCESS ||
            info == nullptr) {
            err = "not a QNN context binary: " + path;
            break;
        }
        const QnnSystemContext_GraphInfo_t * graphs   = nullptr;
        uint32_t                             n_graphs = 0;
        if (info->version == QNN_SYSTEM_CONTEXT_BINARY_INFO_VERSION_1) {
            graphs   = info->contextBinaryInfoV1.graphs;
            n_graphs = info->contextBinaryInfoV1.numGraphs;
        } else if (info->version == QNN_SYSTEM_CONTEXT_BINARY_INFO_VERSION_2) {
            graphs   = info->contextBinaryInfoV2.graphs;
            n_graphs = info->contextBinaryInfoV2.numGraphs;
        } else if (info->version == QNN_SYSTEM_CONTEXT_BINARY_INFO_VERSION_3) {
            graphs   = info->contextBinaryInfoV3.graphs;
            n_graphs = info->contextBinaryInfoV3.numGraphs;
        }
        if (graphs == nullptr || n_graphs == 0) {
            err = "the context binary holds no graph";
            break;
        }
        const char *         graph_name = nullptr;
        const Qnn_Tensor_t * in         = nullptr;
        const Qnn_Tensor_t * out        = nullptr;
        uint32_t             n_in = 0, n_out = 0;
        const auto &         gi = graphs[0];
        // The three versions start with the same five fields.
        if (gi.version == QNN_SYSTEM_CONTEXT_GRAPH_INFO_VERSION_1 ||
            gi.version == QNN_SYSTEM_CONTEXT_GRAPH_INFO_VERSION_2 ||
            gi.version == QNN_SYSTEM_CONTEXT_GRAPH_INFO_VERSION_3) {
            graph_name = gi.graphInfoV1.graphName;
            in         = gi.graphInfoV1.graphInputs;
            n_in       = gi.graphInfoV1.numGraphInputs;
            out        = gi.graphInfoV1.graphOutputs;
            n_out      = gi.graphInfoV1.numGraphOutputs;
        }
        if (graph_name == nullptr || in == nullptr || out == nullptr) {
            err = "unsupported graph description in the context binary";
            break;
        }
        g->name_ = graph_name;
        g->inputs_.resize(n_in);
        g->outputs_.resize(n_out);
        g->impl_->in.assign(in, in + n_in);
        g->impl_->out.assign(out, out + n_out);
        bool described = true;
        for (uint32_t i = 0; i < n_in && described; ++i) {
            described = describe_tensor(in[i], g->inputs_[i], err);
        }
        for (uint32_t i = 0; i < n_out && described; ++i) {
            described = describe_tensor(out[i], g->outputs_[i], err);
        }
        if (!described) {
            break;
        }
        ok = true;
    } while (false);

    // The copied Qnn_Tensor_t entries still point into the header that
    // systemContextFree releases: repoint them at storage the Graph owns.
    if (ok) {
        auto adopt = [&](std::vector<Qnn_Tensor_t> & qnn, std::vector<Tensor> & mine) {
            for (size_t i = 0; i < qnn.size(); ++i) {
                g->impl_->dims.push_back(mine[i].dims);
                Qnn_Tensor_t & t            = qnn[i];
                TENSOR_FIELD(t, name)       = mine[i].name.c_str();
                TENSOR_FIELD(t, dimensions) = g->impl_->dims.back().data();
                TENSOR_FIELD(t, memType)    = QNN_TENSORMEMTYPE_RAW;
                Qnn_ClientBuffer_t buf;
                buf.data                   = mine[i].data.data();
                buf.dataSize               = static_cast<uint32_t>(mine[i].data.size());
                TENSOR_FIELD(t, clientBuf) = buf;
                if (t.version == QNN_TENSOR_VERSION_2) {
                    t.v2.isDynamicDimensions = nullptr;
                }
            }
        };
        g->impl_->dims.reserve(g->inputs_.size() + g->outputs_.size());
        adopt(g->impl_->in, g->inputs_);
        adopt(g->impl_->out, g->outputs_);
    }
    if (sys_ctx != nullptr) {
        b->sys.systemContextFree(sys_ctx);
    }

    if (ok) {
        const auto t0 = std::chrono::steady_clock::now();
        vote_power(*b, true);
        const auto e = b->api.contextCreateFromBinary(b->backend, b->device, nullptr, map, size, &g->impl_->context,
                                                      nullptr);
        vote_power(*b, false);
        if (e != QNN_SUCCESS) {
            err = error_text(*b, "QnnContext_createFromBinary", e);
            ok  = false;
        } else {
            const double ms =
                std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t0).count();
            logf(false, "context %s: %.1f MB loaded in %.0f ms", g->name_.c_str(), size / 1048576.0, ms);
        }
    }
    munmap(map, size);

    if (ok) {
        if (const auto e = b->api.graphRetrieve(g->impl_->context, g->name_.c_str(), &g->impl_->graph);
            e != QNN_SUCCESS) {
            err = error_text(*b, "QnnGraph_retrieve", e);
            ok  = false;
        }
    }
    if (!ok) {
        logf(true, "NPU graph load failed: %s", err.c_str());
        return nullptr;
    }
    return g;
}

Graph::~Graph() {
    if (impl_ != nullptr && impl_->context != nullptr && impl_->backend->api.contextFree != nullptr) {
        impl_->backend->api.contextFree(impl_->context, nullptr);
    }
}

Tensor * Graph::input(const std::string & name) {
    for (auto & t : inputs_) {
        if (t.name == name) {
            return &t;
        }
    }
    return nullptr;
}

Tensor * Graph::output(const std::string & name) {
    for (auto & t : outputs_) {
        if (t.name == name) {
            return &t;
        }
    }
    return nullptr;
}

bool Graph::run(std::string & err) {
    Backend &  b  = *impl_->backend;
    const auto t0 = std::chrono::steady_clock::now();
    vote_power(b, true);
    const auto e =
        b.api.graphExecute(impl_->graph, impl_->in.data(), static_cast<uint32_t>(impl_->in.size()), impl_->out.data(),
                           static_cast<uint32_t>(impl_->out.size()), nullptr, nullptr);
    vote_power(b, false);
    last_run_ms_ = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t0).count();
    if (e != QNN_SUCCESS) {
        err = error_text(b, "QnnGraph_execute", e);
        logf(true, "%s", err.c_str());
        return false;
    }
    return true;
}

}  // namespace verbatim::npu

#else  // !VERBATIM_HAVE_QNN: built without the QNN headers

namespace verbatim::npu {

void set_library_dir(const std::string &) {}

bool available(std::string & why) {
    why = "this build has no NPU support";
    return false;
}

std::string describe() {
    return {};
}

bool Tensor::set_f32(const float *, size_t) {
    return false;
}

bool Tensor::get_f32(float *, size_t) const {
    return false;
}

struct Graph::Impl {};

std::unique_ptr<Graph> Graph::load(const std::string &, std::string & err) {
    err = "this build has no NPU support";
    return nullptr;
}

Graph::~Graph() = default;

Tensor * Graph::input(const std::string &) {
    return nullptr;
}

Tensor * Graph::output(const std::string &) {
    return nullptr;
}

bool Graph::run(std::string & err) {
    err = "this build has no NPU support";
    return false;
}

}  // namespace verbatim::npu

#endif
