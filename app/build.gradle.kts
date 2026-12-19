plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

val nativeJobs: String? = providers.gradleProperty("verbatim.nativeJobs").orNull

android {
    namespace = "dev.verbatim.demo"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.verbatim.demo"
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            // arm64-v8a: Galaxy S25 실기기용, x86_64: 에뮬레이터 검증용. 두 ABI를 APK 하나에 담는다.
            abiFilters += listOf("arm64-v8a", "x86_64")
        }

        externalNativeBuild {
            cmake {
                // debug variant에서도 추론 코드는 최적화 빌드로 컴파일한다.
                arguments += listOf("-DCMAKE_BUILD_TYPE=Release", "-DANDROID_STL=c++_static")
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

    buildTypes {
        release {
            isMinifyEnabled = false
            // 데모 앱이므로 release도 debug 키로 서명해 바로 설치할 수 있게 한다.
            signingConfig = signingConfigs.getByName("debug")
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
    debugImplementation(libs.androidx.compose.ui.tooling)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}
