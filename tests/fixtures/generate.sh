#!/usr/bin/env bash
set -euo pipefail

# Deterministic synthetic test media generator for BladeCut QA & CI.
# Never commit generated binary videos to git; run this script locally or in CI.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="${1:-$SCRIPT_DIR/generated}"
mkdir -p "$OUT_DIR"

echo "[fixtures] Output directory: $OUT_DIR"

# 1. gop2s_h264_aac.mp4
# SMPTE bars + burned-in frame/timecode text, exact 2s GOP (60 frames @ 30fps, scenecut=0),
# 10s duration, stereo AAC audio (440Hz left / 880Hz right) for A/V sync verification.
echo "[fixtures] Generating gop2s_h264_aac.mp4 ..."
ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i "smptebars=size=1280x720:rate=30:duration=10" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=10" \
  -f lavfi -i "sine=frequency=880:sample_rate=48000:duration=10" \
  -filter_complex "\
    [0:v]drawbox=x=24:y=24:w=430:h=64:color=black@0.72:t=fill,\
drawtext=text='GOP2S  %{pts\:hms}  F=%{frame_num}':x=40:y=42:fontsize=28:fontcolor=white:box=0[v];\
    [1:a][2:a]amerge=inputs=2[a]" \
  -map "[v]" -map "[a]" \
  -c:v libx264 -preset veryfast -crf 20 -pix_fmt yuv420p \
  -g 60 -keyint_min 60 -sc_threshold 0 -bf 2 \
  -c:a aac -b:a 128k -ac 2 -ar 48000 \
  -movflags +faststart \
  "$OUT_DIR/gop2s_h264_aac.mp4"

# 2. bframes_hevc_multi.mkv
# HEVC with B-frames + 2 distinct audio tracks (English 440Hz, Portuguese 660Hz)
# + 1 SRT subtitle track + 3 chapters. Tests Matroska dts_heuristic, multi-audio,
# subtitle preservation (-default_mode infer_no_subs), chapters, and universal decode.
echo "[fixtures] Generating bframes_hevc_multi.mkv ..."
TMP_SRT="$OUT_DIR/.tmp_sub.srt"
TMP_META="$OUT_DIR/.tmp_chapters.ffmeta"

cat > "$TMP_SRT" <<'EOF'
1
00:00:00,200 --> 00:00:03,800
BladeCut Chapter One Subtitle

2
00:00:04,200 --> 00:00:07,800
BladeCut Chapter Two HEVC B-Frames

3
00:00:08,100 --> 00:00:11,600
BladeCut Chapter Three Outro
EOF

cat > "$TMP_META" <<'EOF'
;FFMETADATA1
title=BladeCut HEVC Multi-Track Fixture
[CHAPTER]
TIMEBASE=1/1000
START=0
END=4000
title=Intro
[CHAPTER]
TIMEBASE=1/1000
START=4000
END=8000
title=Middle Section
[CHAPTER]
TIMEBASE=1/1000
START=8000
END=12000
title=Outro
EOF

ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i "testsrc2=size=1280x720:rate=30:duration=12" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=12" \
  -f lavfi -i "sine=frequency=660:sample_rate=48000:duration=12" \
  -i "$TMP_SRT" \
  -i "$TMP_META" \
  -map 0:v:0 -map 1:a:0 -map 2:a:0 -map 3:s:0 -map_metadata 4 -map_chapters 4 \
  -c:v libx265 -preset ultrafast -crf 24 -pix_fmt yuv420p \
  -x265-params "keyint=60:min-keyint=60:scenecut=0:bframes=4:open-gop=0:log-level=error" \
  -c:a:0 aac -b:a:0 128k -metadata:s:a:0 language=eng -metadata:s:a:0 title="English 440Hz" \
  -c:a:1 libopus -b:a:1 96k -metadata:s:a:1 language=por -metadata:s:a:1 title="Portuguese 660Hz" \
  -c:s srt -metadata:s:s:0 language=eng -metadata:s:s:0 title="English Subtitles" \
  -disposition:s:0 0 -default_mode infer_no_subs \
  "$OUT_DIR/bframes_hevc_multi.mkv"

rm -f "$TMP_SRT" "$TMP_META"

# 3. rotated_portrait.mov
# Horizontal 1280x720 coded video with 90-degree Display Matrix rotation metadata
# + PCM audio (tests MOV/PCM & Display Matrix preservation across lossless cut).
echo "[fixtures] Generating rotated_portrait.mov ..."
TMP_UNROT="$OUT_DIR/.tmp_unrotated.mov"
ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i "testsrc=size=1280x720:rate=30:duration=6" \
  -f lavfi -i "sine=frequency=523:sample_rate=48000:duration=6" \
  -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -g 30 -keyint_min 30 -sc_threshold 0 \
  -c:a pcm_s16le -ar 48000 -ac 2 \
  "$TMP_UNROT"
ffmpeg -hide_banner -loglevel error -y \
  -display_rotation:v:0 270 \
  -i "$TMP_UNROT" \
  -c copy \
  "$OUT_DIR/rotated_portrait.mov"
rm -f "$TMP_UNROT"

# 4. vfr_screen.mp4
# Variable frame rate (VFR) simulation: first 3s at 15fps, middle 3s at 60fps, last 3s at 24fps,
# concatenated into a single VFR MP4 using non-uniform PTS spacing.
echo "[fixtures] Generating vfr_screen.mp4 ..."
ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i "color=c=#181C24:size=960x540:rate=60:duration=8" \
  -f lavfi -i "sine=frequency=330:sample_rate=48000:duration=8" \
  -vf "drawtext=text='VFR  %{pts\:hms}  F=%{frame_num}':x=36:y=36:fontsize=30:fontcolor=white,\
select='if(lt(t,2.5),not(mod(n,4)),if(lt(t,5.5),1,not(mod(n,3))))'" \
  -fps_mode vfr \
  -c:v libx264 -preset veryfast -crf 22 -pix_fmt yuv420p -g 60 \
  -c:a aac -b:a 96k -ar 48000 \
  "$OUT_DIR/vfr_screen.mp4"

# 5. silence_podcast.mp4
# Speech-like tone bursts separated by clean 2.2s silent pauses (for silence detector tests).
echo "[fixtures] Generating silence_podcast.mp4 ..."
ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i "color=c=#0B0C0E:size=640x360:rate=24:duration=12" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=12" \
  -af "volume='if(between(t,2.0,4.5)+between(t,7.0,9.5),0,1)':eval=frame" \
  -c:v libx264 -preset ultrafast -crf 28 -pix_fmt yuv420p -g 24 \
  -c:a aac -b:a 96k -ar 48000 \
  "$OUT_DIR/silence_podcast.mp4"

# 6. corrupted_truncated.mp4
# Truncated MP4 missing trailing moov atom (simulates crashed recording).
# Must return structured BladeCutError and NEVER panic.
echo "[fixtures] Generating corrupted_truncated.mp4 ..."
head -c 16384 "$OUT_DIR/rotated_portrait.mov" > "$OUT_DIR/corrupted_truncated.mp4"

echo "[fixtures] Done! Generated files:"
ls -lh "$OUT_DIR"
