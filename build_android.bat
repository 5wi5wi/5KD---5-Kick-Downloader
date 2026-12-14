@echo off
setlocal

set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if "%ANDROID_HOME%"=="" set "ANDROID_HOME=%LOCALAPPDATA%\Android\Sdk"

rem Prefer the newest NDK installed under %ANDROID_HOME%\ndk (override with ANDROID_NDK_HOME).
if not defined ANDROID_NDK_HOME (
    for /f "delims=" %%D in ('dir /b /ad /o-n "%ANDROID_HOME%\ndk" 2^>nul') do (
        if not defined ANDROID_NDK_HOME set "ANDROID_NDK_HOME=%ANDROID_HOME%\ndk\%%D"
    )
)
if not defined ANDROID_NDK_HOME (
    echo [ERROR] No Android NDK found under "%ANDROID_HOME%\ndk".
    echo   Install one with: sdkmanager "ndk;27.3.13750724"
    exit /b 1
)

rem Reuse any JDK already on JAVA_HOME/PATH; otherwise pick the newest Adoptium or
rem the Android Studio runtime instead of pinning one machine-specific patch version.
if not defined JAVA_HOME (
    for /f "delims=" %%J in ('dir /b /ad /o-n "%ProgramFiles%\Eclipse Adoptium\jdk-*" 2^>nul') do (
        if not defined JAVA_HOME set "JAVA_HOME=%ProgramFiles%\Eclipse Adoptium\%%J"
    )
)
if not defined JAVA_HOME if exist "%ProgramFiles%\Android\Android Studio\jbr\bin\java.exe" set "JAVA_HOME=%ProgramFiles%\Android\Android Studio\jbr"
if defined JAVA_HOME set "PATH=%JAVA_HOME%\bin;%PATH%"

set "GRADLE_TASK=assembleDebug"
if /i "%~1"=="release" set "GRADLE_TASK=assembleRelease"

echo [1/2] Building Rust JNI libraries (arm64-v8a, x86_64) with NDK %ANDROID_NDK_HOME%...
cargo ndk --platform 26 -t arm64-v8a -t x86_64 -o android/app/src/main/jniLibs build --release --lib
if errorlevel 1 exit /b 1

echo [2/2] Building Android APK (%GRADLE_TASK%)...
pushd android
call gradlew.bat %GRADLE_TASK%
set "EXIT_CODE=%ERRORLEVEL%"
popd
exit /b %EXIT_CODE%
