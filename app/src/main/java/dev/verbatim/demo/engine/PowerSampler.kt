package dev.verbatim.demo.engine

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.SystemClock
import kotlin.math.abs

/**
 * 배터리 전류와 전압을 일정한 간격으로 읽는다. 성능 측정에서 전사에 든 전력을 잴 때 쓴다.
 *
 * 기기 전체가 배터리에서 꺼내 쓰는 전력이므로 화면과 통신이 쓰는 몫도 들어 있다.
 * 충전 중에는 충전 전류가 섞이므로 값을 쓸 수 없다.
 */
class PowerSampler(context: Context, private val intervalMs: Long = 100L) {

    /**
     * @param timeMs 읽은 시각([SystemClock.elapsedRealtime])
     * @param microAmps 배터리 전류(µA). 방전일 때의 부호는 기기마다 다르다.
     * @param milliVolts 시스템이 마지막으로 알린 배터리 전압(mV). 전류보다 드물게 바뀐다.
     * @param microAmpHours 배터리에 남은 전하량(µAh)
     */
    data class Sample(val timeMs: Long, val microAmps: Int, val milliVolts: Int, val microAmpHours: Int)

    private val app = context.applicationContext
    private val battery = app.getSystemService(BatteryManager::class.java)
    private val samples = ArrayList<Sample>()
    private var thread: Thread? = null

    @Volatile
    private var running = false

    /** 충전기에 연결돼 있는지 여부. 연결돼 있으면 읽은 전류에 충전 전류가 섞인다. */
    val plugged: Boolean get() = (batteryStatus()?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0

    fun start() {
        check(thread == null) { "already started" }
        running = true
        thread = Thread({
            var milliVolts = 0
            var n = 0
            while (running) {
                if (n++ % VOLTAGE_EVERY == 0) milliVolts = readMilliVolts()
                val sample = Sample(
                    SystemClock.elapsedRealtime(),
                    battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW),
                    milliVolts,
                    battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CHARGE_COUNTER),
                )
                synchronized(samples) { samples += sample }
                try {
                    Thread.sleep(intervalMs)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }, "verbatim-power").also { it.start() }
    }

    /** 읽기를 멈추고 지금까지 읽은 값을 돌려준다. 시작하지 않았으면 빈 목록. */
    fun stop(): List<Sample> {
        running = false
        thread?.join()
        thread = null
        return synchronized(samples) { samples.toList() }
    }

    /** 전압은 배터리 상태 broadcast에만 들어 있다. */
    private fun readMilliVolts(): Int = batteryStatus()?.getIntExtra(BatteryManager.EXTRA_VOLTAGE, 0) ?: 0

    private fun batteryStatus(): Intent? = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))

    companion object {
        /** 전압을 읽는 간격. 전류를 이 횟수만큼 읽을 때마다 한 번 읽는다. */
        private const val VOLTAGE_EVERY = 10

        /** [fromMs]부터 [toMs]까지 읽은 값의 평균 전력(mW). 그 사이에 읽은 값이 없으면 0. */
        fun meanMilliWatts(samples: List<Sample>, fromMs: Long, toMs: Long): Float {
            var sum = 0.0
            var n = 0
            for (s in samples) {
                if (s.timeMs < fromMs || s.timeMs > toMs) continue
                sum += abs(s.microAmps) / 1000.0 * s.milliVolts / 1000.0
                n++
            }
            return if (n == 0) 0f else (sum / n).toFloat()
        }

        /** 값이 앞의 것과 달라진 지점만 남긴다. 시각만 다른 값이 대부분이라 기록할 양이 크게 준다. */
        fun changes(samples: List<Sample>): List<Sample> = samples.filterIndexed { i, s ->
            val p = samples.getOrNull(i - 1)
            p == null || i == samples.lastIndex ||
                p.microAmps != s.microAmps || p.milliVolts != s.milliVolts || p.microAmpHours != s.microAmpHours
        }
    }
}
