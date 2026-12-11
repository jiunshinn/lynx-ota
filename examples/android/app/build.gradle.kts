plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.jetbrains.kotlin.android)
}

android {
    namespace = "com.lynx.kotlinemptyproject"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.lynx.kotlinemptyproject"
        minSdk = 24
        targetSdk = 34
        versionCode = 1
        versionName = "1.0"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        vectorDrawables {
            useSupportLibrary = true
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    buildFeatures {
        compose = true
    }
    composeOptions {
        kotlinCompilerExtensionVersion = "1.5.1"
    }
    // lynx-ota: glue and bindings come straight from the repo. Run
    // scripts/build-android.sh (repo root) first to create build/android.
    sourceSets {
        getByName("main") {
            java.srcDirs("../../../native/android/src/main/java", "../../../build/android/kotlin")
            jniLibs.srcDirs("../../../build/android/jniLibs")
        }
    }
    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
}

dependencies {

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.ui)
    implementation(libs.androidx.ui.graphics)
    implementation(libs.androidx.ui.tooling.preview)
    implementation(libs.androidx.material3)
    debugImplementation(libs.androidx.ui.tooling)
    debugImplementation(libs.androidx.ui.test.manifest)

    // lynx-ota (Rust core through UniFFI/JNA)
    implementation("net.java.dev.jna:jna:5.14.0@aar")

    // lynx dependencies
    implementation("org.lynxsdk.lynx:lynx:4.1.0")
    implementation("org.lynxsdk.lynx:lynx-jssdk:4.1.0")
    implementation("org.lynxsdk.lynx:lynx-trace:4.1.0")
    implementation("org.lynxsdk.lynx:primjs:4.1.1")

    // integrating image-service
    implementation("org.lynxsdk.lynx:lynx-service-image:4.1.0")

    // image-service dependencies, if not added, images cannot be loaded; if the host APP needs to use other image libraries, you can customize the image-service and remove this dependency
    implementation("com.facebook.fresco:fresco:2.3.0")
    implementation("com.facebook.fresco:animated-gif:2.3.0")
    implementation("com.facebook.fresco:animated-webp:2.3.0")
    implementation("com.facebook.fresco:webpsupport:2.3.0")
    implementation("com.facebook.fresco:animated-base:2.3.0")

    // integrating log-service
    implementation("org.lynxsdk.lynx:lynx-service-log:4.1.0")

    // integrating http-service
    implementation("org.lynxsdk.lynx:lynx-service-http:4.1.0")

    implementation("com.squareup.okhttp3:okhttp:4.9.0")

    // add devtool's dependencies
    implementation("org.lynxsdk.lynx:lynx-devtool:4.1.0")
    implementation("org.lynxsdk.lynx:lynx-service-devtool:4.1.0")

    // integrating XElement
    implementation("org.lynxsdk.lynx:xelement:4.1.0")
    implementation("org.lynxsdk.lynx:xelement-input:4.1.0")
    implementation("org.lynxsdk.lynx:xelement-overlay:4.1.0")
    implementation("org.lynxsdk.lynx:xelement-svg:4.1.0")
    implementation("org.lynxsdk.lynx:servalsvg:0.0.1-alpha.3")
    implementation("org.lynxsdk.lynx:xelement-refresh:4.1.0")
}
