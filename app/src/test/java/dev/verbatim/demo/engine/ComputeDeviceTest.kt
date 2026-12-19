package dev.verbatim.demo.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ComputeDeviceTest {

    @Test
    fun `a Vulkan row is parsed`() {
        val device = ComputeDevice.parse("1\tvulkan\tVulkan0\tAdreno (TM) 830\t2\t17126031360")!!
        assertEquals(1, device.index)
        assertEquals("vulkan:Vulkan0", device.id)
        assertEquals(ComputeDevice.VULKAN, device.backend)
        assertEquals("Vulkan", device.backendLabel)
        assertEquals(17_126_031_360L, device.memoryBytes)
    }

    @Test
    fun `an OpenCL row is recognised by its name`() {
        // 런타임은 OpenCL 장치의 종류를 "gpu"로만 알려 준다.
        val device = ComputeDevice.parse("2\tgpu\tGPUOpenCL\tQUALCOMM Adreno(TM) 830\t1\t0")!!
        assertEquals("gpu:GPUOpenCL", device.id)
        assertEquals(ComputeDevice.OPENCL, device.backend)
        assertEquals("OpenCL", device.backendLabel)
    }

    @Test
    fun `the CPU row and broken rows are skipped`() {
        assertNull(ComputeDevice.parse("0\tcpu\tCPU\tCPU\t0\t0"))
        assertNull(ComputeDevice.parse("1\tvulkan\tVulkan0"))
        assertNull(ComputeDevice.parse(null))
    }
}
