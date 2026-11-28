// Application-local Direct3D 12 runtime selection for x64 Windows 10 builds.
// Export aliases keep these names distinct from unexported upstream variables.
#ifndef PALMVI_AGILITY_VERSION
#define PALMVI_AGILITY_VERSION 620
#endif
const unsigned int PalmVISDKVersion = PALMVI_AGILITY_VERSION;
const char *const PalmVISDKPath = ".\\D3D12\\";
#pragma comment(linker, "/export:D3D12SDKVersion=PalmVISDKVersion,DATA")
#pragma comment(linker, "/export:D3D12SDKPath=PalmVISDKPath,DATA")
