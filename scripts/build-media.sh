#!/usr/bin/env bash
# Run in Git Bash from .tools/media with the extracted sources and tools on PATH.
set -eu
prefix="$PWD/static"
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
export CC=x86_64-w64-mingw32-clang AR=llvm-ar RANLIB=llvm-ranlib
if [ ! -f "$prefix/lib/libx264.a" ]; then
  (cd x264-snapshot-20191217-2245-stable
   bash configure --host=x86_64-w64-mingw32 --enable-static --disable-cli --bit-depth=8 --disable-opencl --prefix="$prefix"
   make -j6 install)
fi
cd ffmpeg-7.1.1
bash configure --target-os=mingw32 --arch=x86_64 --enable-cross-compile \
  --cc="$CC" --ar="$AR" --ranlib="$RANLIB" --nm=llvm-nm --strip=llvm-strip \
  --pkg-config=pkgconf --pkg-config-flags=--static --extra-ldflags=-static \
  --disable-everything --disable-autodetect --disable-network --disable-debug \
  --disable-doc --disable-ffprobe --disable-ffplay --disable-shared --enable-static \
  --enable-gpl --enable-version3 --enable-libx264 --enable-mediafoundation \
  --enable-indev=dshow,lavfi --enable-protocol=file,pipe \
  --enable-demuxer=rawvideo,matroska,wav,mov --enable-muxer=matroska,rawvideo,null,mp4 \
  --enable-parser=h264,mjpeg --enable-decoder=rawvideo,wrapped_avframe,mjpeg,h264,pcm_s16le,aac \
  --enable-encoder=rawvideo,libx264,h264_mf,wrapped_avframe,aac,pcm_s16le \
  --enable-filter=color,scale,crop,format,fps,select,pad,setsar,aresample,aformat
# FFmpeg 7.1.1 uses this helper from h2645_sei even with HEVC disabled.
sed -i 's/h264_sei.o h2645_sei.o$/h264_sei.o h2645_sei.o aom_film_grain.o/' libavcodec/Makefile
make -j6 ffmpeg.exe
