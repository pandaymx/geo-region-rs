package io.github.pandaymx.georegion;

import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;

/**
 * 原生库加载器 (包内使用)。
 *
 * <p>两级查找策略:
 * <ol>
 *   <li>{@code System.loadLibrary("qxg_jni")}: 依赖 {@code java.library.path} /
 *       {@code LD_LIBRARY_PATH} (Android APK jniLibs 或容器直接挂载 so 的部署方式);</li>
 *   <li>失败则从 classpath 内嵌资源 {@code /native/<arch>/<libname>} 释放到
 *       临时目录后 {@link System#load} 绝对路径加载 —— 适配 Spring Boot fat-jar
 *       单文件部署 (so 打进 jar, 无需外部挂载)。</li>
 * </ol>
 */
final class GeoRegionNative {

    private static volatile boolean loaded;

    private GeoRegionNative() {}

    static void load() {
        if (loaded) {
            return;
        }
        synchronized (GeoRegionNative.class) {
            if (loaded) {
                return;
            }
            // 1) 标准 path 查找 (Android jniLibs / 显式挂载部署)
            try {
                System.loadLibrary("qxg_jni");
                loaded = true;
                return;
            } catch (UnsatisfiedLinkError ignore) {
                // fall through: 尝试 classpath 内嵌释放
            }
            // 2) fat-jar 内嵌资源释放
            String resource = embeddedResourcePath();
            try (InputStream in = GeoRegionNative.class.getResourceAsStream(resource)) {
                if (in == null) {
                    throw new UnsatisfiedLinkError(
                            "libqxg_jni 未找到: java.library.path 无该库, classpath 也无内嵌资源 "
                                    + resource
                                    + " (把 dist/desktop/<platform>/libqxg_jni.so 归档进 resources/native/<arch>/)");
                }
                Path dir = Files.createTempDirectory("qxg-native-");
                Path target = dir.resolve(embeddedLibName());
                Files.copy(in, target, StandardCopyOption.REPLACE_EXISTING);
                System.load(target.toAbsolutePath().toString());
                loaded = true;
            } catch (IOException e) {
                throw new UnsatisfiedLinkError("释放内嵌原生库失败: " + e.getMessage());
            }
        }
    }

    private static String embeddedLibName() {
        String os = System.getProperty("os.name", "").toLowerCase();
        if (os.contains("win")) {
            return "qxg_jni.dll";
        }
        if (os.contains("mac") || os.contains("darwin")) {
            return "libqxg_jni.dylib";
        }
        return "libqxg_jni.so";
    }

    private static String embeddedResourcePath() {
        String arch = System.getProperty("os.arch", "").toLowerCase();
        String dir = arch.contains("aarch64") || arch.contains("arm64") ? "aarch64" : "x86_64";
        return "/native/" + dir + "/" + embeddedLibName();
    }
}
