@echo off
setlocal
if "%~1"=="" (
    echo Usage: build.cmd PATH_TO_SCRIPTHOOK_SDK_CHECKOUT [OUTPUT_FOLDER]
    exit /b 2
)
set "SDK=%~f1\sdk\include"
if not exist "%SDK%\shvi\natives_full.hpp" (
    echo SDK headers missing in "%SDK%".
    exit /b 2
)
set "OUT=%~dp0..\..\target\seat-probe"
if not "%~2"=="" set "OUT=%~f2"
if not exist "%OUT%" mkdir "%OUT%" || exit /b 1
pushd "%OUT%" || exit /b 1
cl /nologo /std:c++20 /EHsc /O2 /MT /LD /I"%SDK%" "%~dp0seat_probe.cpp" /link /OUT:PalmVI-Seat-Probe.asi || exit /b 1
cl /nologo /std:c++20 /EHsc /O2 /MT /I"%SDK%" "%~dp0check_probe.cpp" /Fe:check_probe.exe || exit /b 1
check_probe.exe || exit /b 1
popd
