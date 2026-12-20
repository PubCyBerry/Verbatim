// Runs Qualcomm QNN context binaries on the Hexagon NPU (the HTP backend).
//
// A context binary is a graph already compiled for one SoC family: fixed
// shapes, weights included. The runner loads it, exposes its inputs and
// outputs as float buffers and executes it. It knows nothing about speech.
//
// The QNN libraries are loaded at run time (libQnnHtp.so, libQnnSystem.so).
// On a device without them, or without an NPU they support, `available`
// returns false and nothing else may be called.

#pragma once

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <vector>

namespace verbatim::npu {

// Where the DSP finds libQnnHtp*Skel.so: the app's native library directory.
// Has an effect only before the first `available` call.
void set_library_dir(const std::string & dir);

// Loads the QNN libraries and creates the backend, once per process. `why`
// gets the reason when it returns false.
bool available(std::string & why);

// One line about the backend for the log and the settings screen, e.g.
// "Hexagon HTP v79, SoC 69, QNN 2.53.0". Empty before a successful `available`.
std::string describe();

// One input or output of a graph.
struct Tensor {
    std::string           name;
    std::vector<uint32_t> dims;
    size_t                elements  = 0;
    size_t                elem_size = 0;      // bytes per element in the graph's own type
    bool                  is_f16    = false;  // FLOAT_16
    bool                  is_f32    = false;  // FLOAT_32
    std::vector<uint8_t>  data;               // the graph's own type, row-major

    // Float view of a FLOAT_16 / FLOAT_32 tensor. `n` must equal `elements`.
    bool set_f32(const float * src, size_t n);
    bool get_f32(float * dst, size_t n) const;
};

// One loaded context binary and its first graph.
class Graph {
  public:
    // Returns null and fills `err` on failure. Loading a large binary takes
    // seconds: the weights are handed to the DSP.
    static std::unique_ptr<Graph> load(const std::string & path, std::string & err);
    ~Graph();

    Graph(const Graph &)             = delete;
    Graph & operator=(const Graph &) = delete;

    const std::string & name() const { return name_; }
    std::vector<Tensor> & inputs() { return inputs_; }
    std::vector<Tensor> & outputs() { return outputs_; }
    Tensor *              input(const std::string & name);
    Tensor *              output(const std::string & name);

    // Executes the graph on the inputs' current data. Not thread-safe.
    bool run(std::string & err);

    // Wall time of the last `run`, in milliseconds.
    double last_run_ms() const { return last_run_ms_; }

  private:
    Graph() = default;

    struct Impl;
    std::unique_ptr<Impl> impl_;
    std::string           name_;
    std::vector<Tensor>   inputs_;
    std::vector<Tensor>   outputs_;
    double                last_run_ms_ = 0.0;
};

}  // namespace verbatim::npu
