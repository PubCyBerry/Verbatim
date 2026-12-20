package dev.verbatim.demo.engine

/**
 * 모델을 실행할 수 있는 GPU 장치나 NPU 하나. CPU는 항상 쓸 수 있으므로 목록에 넣지 않는다.
 *
 * GPU에는 모델 전체를 올린다. NPU는 모델의 encoder만 실행하고 나머지는 CPU가 실행한다.
 */
data class ComputeDevice(
    /** 런타임에 등록된 순서. 이 프로세스 안에서만 유효하다. NPU는 런타임의 장치가 아니므로 -1. */
    val index: Int,
    /** 런타임이 분류한 종류. Vulkan은 "vulkan", OpenCL은 "gpu". NPU는 [NPU]. */
    val kind: String,
    /** 백엔드가 붙인 장치 이름. 예: "Vulkan0", "GPUOpenCL", "QNN" */
    val name: String,
    /** 드라이버가 알려 준 장치 이름. 예: "Adreno (TM) 830", "Hexagon HTP v79" */
    val description: String,
    val memoryBytes: Long,
) {
    /** 설정에 저장하는 식별자. 순서가 바뀌어도 같은 장치를 가리킨다. */
    val id: String get() = "$kind:$name"

    val isNpu: Boolean get() = kind == NPU

    /** 이 장치를 실행하는 백엔드. [VULKAN], [OPENCL] 또는 [NPU]. */
    val backend: String get() = if (name.contains("OpenCL", ignoreCase = true)) OPENCL else kind

    /** 화면에 적는 백엔드 이름. */
    val backendLabel: String get() = backendLabel(backend)

    /** 화면에 적는 장치 이름. 예: "GPU (Vulkan)", "NPU (QNN)" */
    val title: String get() = if (isNpu) "NPU ($name)" else "GPU ($backendLabel)"

    companion object {
        const val CPU_ID = "cpu"
        const val VULKAN = "vulkan"
        const val OPENCL = "opencl"
        const val NPU = "npu"

        fun backendLabel(backend: String): String = when (backend) {
            CPU_ID -> "CPU"
            VULKAN -> "Vulkan"
            OPENCL -> "OpenCL"
            else -> backend.uppercase()
        }

        /** Qualcomm QNN으로 쓰는 NPU. [description]은 QNN이 알려 준 NPU 이름. */
        fun npu(description: String) = ComputeDevice(index = -1, kind = NPU, name = "QNN", description = description, memoryBytes = 0)

        /** [Native.devices]가 돌려준 한 줄("index\tkind\tname\tdescription\ttype\tmemory")을 푼다. GPU가 아니면 null. */
        internal fun parse(row: String?): ComputeDevice? {
            val f = row?.split('\t') ?: return null
            if (f.size < 6) return null
            val type = f[4].toIntOrNull() ?: return null
            if (type != TYPE_GPU && type != TYPE_IGPU) return null
            return ComputeDevice(
                index = f[0].toIntOrNull() ?: return null,
                kind = f[1],
                name = f[2],
                description = f[3],
                memoryBytes = f[5].toLongOrNull() ?: 0L,
            )
        }

        private const val TYPE_GPU = 1
        private const val TYPE_IGPU = 2
    }
}

object ComputeDevices {
    /**
     * 연산 백엔드를 등록하고 GPU 장치 목록을 돌려준다. 다른 네이티브 호출보다 먼저, 프로세스에서 한 번만 부른다.
     *
     * GPU 백엔드를 등록할 때 드라이버 코드가 실행된다. 지난 실행이 그 도중에 끝났다면 [blocked]에 그 백엔드를 넣어 등록하지 않는다.
     *
     * @param blocked 등록하지 않을 백엔드. [ComputeDevice.VULKAN], [ComputeDevice.OPENCL]
     */
    fun init(blocked: Set<String>): List<ComputeDevice> {
        val status = Native.initBackends(
            allowVulkan = ComputeDevice.VULKAN !in blocked,
            allowOpenCl = ComputeDevice.OPENCL !in blocked,
        )
        check(status == Status.OK) { "backend init failed: ${Native.statusString(status)}" }
        return Native.devices().mapNotNull(ComputeDevice::parse)
    }

    /**
     * NPU를 쓸 수 있는지 확인한다. QNN 라이브러리를 열고 NPU 드라이버에 연결해 본다.
     *
     * @param libraryDir 앱의 네이티브 라이브러리 폴더. QNN 라이브러리가 여기에 풀려 있다.
     * @throws IllegalStateException 이 기기에서 NPU를 쓸 수 없을 때. message에 이유가 있다.
     */
    fun probeNpu(libraryDir: String): ComputeDevice = ComputeDevice.npu(Native.npuProbe(libraryDir))
}
