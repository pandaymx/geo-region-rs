# 保护 JNI 入口类与全部 native 方法不被 R8/ProGuard 裁剪或重命名
-keep class io.github.pandaymx.georegion.GeoRegion {
    public static final <fields>;
    public static native <methods>;
}
-keep class io.github.pandaymx.georegion.GeoRegionNative {
    *;
}
