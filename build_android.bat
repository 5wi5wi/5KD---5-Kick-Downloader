@echo off
setlocal

set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if "%ANDROID_HOME%"=="" set "ANDROID_HOME=%LOCALAPPDATA%\Android\Sdk"
if "%ANDROID_NDK_HOME%"=="" set "ANDROID_NDK_HOME=%ANDROID_HOME%\ndk\27.3.13750724"
if "%JAVA_HOME%"=="" set "JAVA_HOME=C:\Program Files\Eclipse Adoptium\jdk-21.0.13.10002-hotspot"

echo [1/2] Building Rust JNI libraries (arm64-v8a, x86_64)...
cargo ndk -t arm64-v8a -t x86_64 -o android/app/src/main/jniLibs build --release --lib
if errorlevel 1 exit /b 1

echo [2/2] Building Android APK...
pushd android
call gradlew.bat assembleDebug
set "EXIT_CODE=%ERRORLEVEL%"
popd
exit /b %EXIT_CODE%
