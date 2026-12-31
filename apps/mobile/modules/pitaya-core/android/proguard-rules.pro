# JNA finds these by name.
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class app.pitaya.core.rust.** { *; }
# Rust finds these by name.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keep class app.pitaya.core.Certificates { *; }
