import com.android.build.api.variant.LibraryAndroidComponentsExtension
import org.gradle.api.tasks.javadoc.Javadoc
import org.gradle.external.javadoc.StandardJavadocDocletOptions

plugins {
    id("com.android.library")
    id("maven-publish")
}

val repoRoot: File = rootDir.parentFile
val libGroupId = findProperty("POM_GROUP_ID")?.toString() ?: "io.github.pandaymx"
val libArtifactId = findProperty("POM_ARTIFACT_ID")?.toString() ?: "geo-region-android"
val libVersion: String = System.getenv("LIB_VERSION")?.takeIf { it.isNotBlank() }
    ?: findProperty("VERSION_NAME")?.toString()
    ?: "0.3.0"

group = libGroupId
version = libVersion

android {
    namespace = "io.github.pandaymx.georegion"
    compileSdk = 37

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
    }

    sourceSets {
        getByName("main") {
            java.directories.add("../../java/src/main/java")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
            withJavadocJar()
        }
    }
}

tasks.withType<Javadoc>().configureEach {
    options.encoding = "UTF-8"
    (options as? StandardJavadocDocletOptions)?.apply {
        addStringOption("Xdoclint:none", "-quiet")
    }
}

abstract class SyncAndroidJniLibs : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val nativeLibs: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @get:Inject
    abstract val fs: FileSystemOperations

    @TaskAction
    fun sync() {
        fs.sync {
            from(nativeLibs)
            into(outputDir)
        }
    }
}

val syncAndroidJniLibs = tasks.register<SyncAndroidJniLibs>("syncAndroidJniLibs") {
    val androidDistDir = repoRoot.resolve("dist/android")
    nativeLibs.from(
        fileTree(androidDistDir) {
            include("arm64-v8a/libqxg_jni.so", "x86_64/libqxg_jni.so")
        }
    )
}

extensions.configure<LibraryAndroidComponentsExtension> {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(
            syncAndroidJniLibs,
            SyncAndroidJniLibs::outputDir,
        )
    }
}

dependencies {
    // 零第三方依赖
}

afterEvaluate {
    publishing {
        publications {
            register<MavenPublication>("release") {
                from(components["release"])
                groupId = libGroupId
                artifactId = libArtifactId
                version = libVersion

                pom {
                    name.set("geo-region-android")
                    description.set("Cross-platform Rust + JNI geo engine Android AAR (16 KB page size ready).")
                    url.set("https://github.com/pandaymx/geo-region-rs")
                    licenses {
                        license {
                            name.set("MIT + NO CLAUDE License (MITNC-1.0)")
                            url.set("https://github.com/pandaymx/geo-region-rs/blob/main/LICENSE")
                        }
                    }
                }
            }
        }

        repositories {
            maven {
                name = "GitHubPackages"
                url = uri("https://maven.pkg.github.com/pandaymx/geo-region-rs")
                credentials {
                    username = System.getenv("GITHUB_ACTOR") ?: findProperty("gpr.user")?.toString() ?: ""
                    password = System.getenv("GITHUB_TOKEN") ?: findProperty("gpr.key")?.toString() ?: ""
                }
            }
        }
    }
}
