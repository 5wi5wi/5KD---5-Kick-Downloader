# Keep OkHttp / Okio internal platform lookups cleanly
-dontwarn okhttp3.**
-dontwarn okio.**
-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**

# Keep AndroidManifest components
-keep class com.fivekd.downloader.MainActivity { *; }
-keep class com.fivekd.downloader.service.DownloadForegroundService { *; }
