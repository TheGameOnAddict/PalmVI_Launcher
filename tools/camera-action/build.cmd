@echo off
setlocal
if "%~1"=="" (
  echo Usage: build.cmd PATH_TO_SCRIPTHOOK_SDK_CHECKOUT [OUTPUT_DIRECTORY]
  exit /b 2
)
set "SDK=%~f1\sdk\include"
if not exist "%SDK%\shvi\natives_full.hpp" exit /b 2
set "OUT=%~dp0..\..\target\camera-action"
if not "%~2"=="" set "OUT=%~f2"
if not exist "%OUT%" mkdir "%OUT%" || exit /b 1
pushd "%OUT%" || exit /b 1
cl /nologo /std:c++20 /EHsc /O2 /MT /LD /I"%SDK%" "%~dp0camera_action.cpp" /link /OUT:PalmVI-Camera-Action.asi || exit /b 1
cl /nologo /std:c++20 /EHsc /O2 /MT /I"%SDK%" "%~dp0check_camera.cpp" /Fe:check_camera.exe || exit /b 1
check_camera.exe || exit /b 1
cl /nologo /std:c++20 /EHsc /O2 /MT /I"%SDK%" "%~dp0check_direct_view.cpp" /Fe:check_direct_view.exe || exit /b 1
check_direct_view.exe || exit /b 1
cl /nologo /std:c++20 /EHsc /O2 /MT "%~dp0check_mouse_smoothing.cpp" /Fe:check_mouse_smoothing.exe || exit /b 1
check_mouse_smoothing.exe || exit /b 1
popd
