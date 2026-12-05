# Prebuilt Linux x86_64 SDK (test artifact)

Built from `native/zvec-pin.txt` plus `native/patches/` on the development host
(glibc 2.38). The CI test matrix runs on Ubuntu 24.04, so this artifact is used
for tests instead of rebuilding the native SDK.

This is **not** the glibc 2.31 release artifact. The release build still has to
produce its own SDK from the pinned source inside the Ubuntu 20.04 builder.
