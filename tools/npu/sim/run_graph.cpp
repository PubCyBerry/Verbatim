// Runs a QNN context binary through the app's runner (app/src/main/cpp/npu)
// on the PC, against the SDK's HTP simulator, and writes the outputs as raw
// float32 files. Used to check a converted model before it goes to a phone.
//
//   run_graph <context.bin> <out_dir> [input_name=file.raw ...]
//
// Each input file holds float32 values in the tensor's row-major order.
// Inputs that are not given stay zero.

#include "qnn_runner.h"

#include <cstdio>
#include <fstream>
#include <string>
#include <vector>

using verbatim::npu::Graph;
using verbatim::npu::Tensor;

static std::string shape(const Tensor & t) {
    std::string s = "[";
    for (size_t i = 0; i < t.dims.size(); ++i) {
        s += (i ? ", " : "") + std::to_string(t.dims[i]);
    }
    return s + "]" + (t.is_f16 ? " f16" : t.is_f32 ? " f32" : " other");
}

int main(int argc, char ** argv) {
    if (argc < 3) {
        std::fprintf(stderr, "usage: run_graph <context.bin> <out_dir> [input_name=file.raw ...]\n");
        return 2;
    }
    std::string err;
    if (!verbatim::npu::available(err)) {
        std::fprintf(stderr, "backend: %s\n", err.c_str());
        return 1;
    }
    std::printf("backend: %s\n", verbatim::npu::describe().c_str());
    auto g = Graph::load(argv[1], err);
    if (g == nullptr) {
        std::fprintf(stderr, "load: %s\n", err.c_str());
        return 1;
    }
    std::printf("graph: %s\n", g->name().c_str());
    for (const auto & t : g->inputs()) {
        std::printf("  in  %s %s\n", t.name.c_str(), shape(t).c_str());
    }
    for (const auto & t : g->outputs()) {
        std::printf("  out %s %s\n", t.name.c_str(), shape(t).c_str());
    }
    for (int i = 3; i < argc; ++i) {
        const std::string arg = argv[i];
        const size_t      eq  = arg.find('=');
        Tensor *          t   = eq == std::string::npos ? nullptr : g->input(arg.substr(0, eq));
        if (t == nullptr) {
            std::fprintf(stderr, "no input for '%s'\n", arg.c_str());
            return 2;
        }
        std::vector<float> v(t->elements);
        std::ifstream      f(arg.substr(eq + 1), std::ios::binary);
        if (!f.read(reinterpret_cast<char *>(v.data()), static_cast<std::streamsize>(v.size() * sizeof(float))) ||
            !t->set_f32(v.data(), v.size())) {
            std::fprintf(stderr, "cannot fill '%s' (%zu float32 values expected)\n", t->name.c_str(), t->elements);
            return 1;
        }
    }
    if (!g->run(err)) {
        std::fprintf(stderr, "run: %s\n", err.c_str());
        return 1;
    }
    std::printf("run: %.1f ms\n", g->last_run_ms());
    for (const auto & t : g->outputs()) {
        std::vector<float> v(t.elements);
        if (!t.get_f32(v.data(), v.size())) {
            std::fprintf(stderr, "output '%s' is not a float tensor\n", t.name.c_str());
            continue;
        }
        std::ofstream f(std::string(argv[2]) + "/" + t.name + ".raw", std::ios::binary);
        f.write(reinterpret_cast<const char *>(v.data()), static_cast<std::streamsize>(v.size() * sizeof(float)));
    }
    return 0;
}
