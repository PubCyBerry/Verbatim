import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

val nativeJobs: String? = providers.gradleProperty("verbatim.nativeJobs").orNull
// GPU(Vulkan) 백엔드 없이 빌드: ./gradlew assembleDebug -Pverbatim.vulkan=false
val vulkan: Boolean = providers.gradleProperty("verbatim.vulkan").orNull?.toBoolean() ?: true
// GPU(OpenCL) 백엔드 없이 빌드: -Pverbatim.opencl=false
val opencl: Boolean = providers.gradleProperty("verbatim.opencl").orNull?.toBoolean() ?: true
// NPU(Qualcomm QNN) 없이 빌드: -Pverbatim.qnn=false
val qnn: Boolean = providers.gradleProperty("verbatim.qnn").orNull?.toBoolean() ?: true
// OpenCL 백엔드의 kernel 소스를 넣는 데 쓰는 Python. PATH에 없으면 -Pverbatim.python=<경로>나 환경 변수로 준다.
val python: String? = providers.gradleProperty("verbatim.python").orElse(providers.environmentVariable("VERBATIM_PYTHON")).orNull

// 버전은 저장소 루트의 version.txt 한 곳에만 적는다. release-please가 릴리스할 때 이 파일을 고친다.
val appVersion: String = providers.fileContents(rootProject.layout.projectDirectory.file("version.txt")).asText.get().trim()
val appVersionCode: Int = appVersion.substringBefore('-').split('.').map(String::toInt)
    .let { (major, minor, patch) -> major * 10_000 + minor * 100 + patch }

// 릴리스 서명 키. .signing/signing.properties(저장소에 올리지 않음)가 있으면 그 키로, 없으면 debug 키로 서명한다.
val signingDir = rootProject.file(".signing")
val signingProperties: Properties? = signingDir.resolve("signing.properties").takeIf { it.isFile }?.let { file ->
    Properties().apply { file.inputStream().use(::load) }
}

android {
    namespace = "dev.verbatim.demo"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.verbatim.demo"
        minSdk = 28
        targetSdk = 36
        versionCode = appVersionCode
        versionName = appVersion

        ndk {
            // arm64-v8a: Galaxy S25 실기기용, x86_64: 에뮬레이터 검증용. 두 ABI를 APK 하나에 담는다.
            abiFilters += listOf("arm64-v8a", "x86_64")
        }

        externalNativeBuild {
            cmake {
                // debug variant에서도 추론 코드는 최적화 빌드로 컴파일한다.
                arguments += listOf("-DCMAKE_BUILD_TYPE=Release", "-DANDROID_STL=c++_static")
                arguments += "-DVERBATIM_VULKAN=${if (vulkan) "ON" else "OFF"}"
                arguments += "-DVERBATIM_OPENCL=${if (opencl) "ON" else "OFF"}"
                arguments += "-DVERBATIM_QNN=${if (qnn) "ON" else "OFF"}"
                if (python != null) arguments += "-DPython3_EXECUTABLE=${python.replace('\\', '/')}"
                // 네이티브 컴파일의 동시 작업 수 제한: ./gradlew assembleDebug -Pverbatim.nativeJobs=6
                if (nativeJobs != null) {
                    arguments += listOf("-DCMAKE_JOB_POOLS=compile=$nativeJobs", "-DCMAKE_JOB_POOL_COMPILE=compile")
                }
                targets += "verbatim_jni"
            }
        }
    }

    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = "3.31.6"
        }
    }

    signingConfigs {
        signingProperties?.let { properties ->
            create("release") {
                storeFile = signingDir.resolve(properties.getProperty("storeFile"))
                storePassword = properties.getProperty("storePassword")
                keyAlias = properties.getProperty("keyAlias")
                keyPassword = properties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }

    androidResources {
        // GGUF와 WAV는 앱이 파일로 복사해 mmap으로 읽으므로 APK 안에서 압축하지 않는다.
        noCompress += listOf("gguf", "wav")
    }

    packaging {
        jniLibs {
            // NPU 쪽 프로세서(DSP)가 libQnnHtpV79Skel.so를 파일 경로로 읽으므로 라이브러리를 설치할 때 풀어 둔다.
            useLegacyPackaging = true
            // QNN runtime에서 Snapdragon 8 Elite(Hexagon v79)의 NPU에 필요한 네 개만 남긴다.
            // 남기는 것: libQnnHtp.so, libQnnSystem.so, libQnnHtpV79Stub.so, libQnnHtpV79Skel.so
            excludes += listOf(
                "**/libQnnDsp*.so", "**/libQnnGpu.so", "**/libQnnHtpPrepare.so",
                "**/libQnnHtpV6*.so", "**/libQnnHtpV73*.so", "**/libQnnHtpV75*.so", "**/libQnnHtpV8*.so",
            )
            // Skel은 Hexagon용 바이너리라 NDK의 strip이 처리하지 못한다.
            keepDebugSymbols += "**/libQnn*.so"
        }
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.kotlinx.coroutines.android)
    // Qualcomm AI Runtime의 QNN 라이브러리. arm64-v8a에만 있고, 코드는 실행 중에 dlopen으로 연다.
    if (qnn) implementation(libs.qnn.runtime)
    debugImplementation(libs.androidx.compose.ui.tooling)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}
