# WebRTC calls Java from its native library by name (JNI), which R8 cannot see.
-keep class org.webrtc.** { *; }
-dontwarn org.webrtc.**
