#!/usr/bin/env bash
# Offline 30 s 720p60 test pattern. The bar reaches the centre, square
# changes colour and soft tone starts at frame 30 of each second.
set -euo pipefail
output="${1:?Pass a new .mp4 output path}"
if [[ "$output" != /* ]]; then output="$PWD/$output"; fi
cd "$(dirname "$0")/.."
ffmpeg -nostdin -n -hide_banner -loglevel error \
  -f lavfi -i "color=c=0x10131A:s=1280x720:r=60:d=30" \
  -f lavfi -i "color=c=0x90AFFF:s=8x80:r=60:d=30" \
  -f lavfi -i "aevalsrc='if(between(mod(n,48000),24000,28799),0.14*sin(2*PI*880*t)*min(1,min(mod(n,48000)-24000,28799-mod(n,48000))/120),0)':s=48000:d=30" \
  -filter_complex "
   [0:v]drawbox=72:93:1136:2:0x303743:fill,
   drawbox=72:48:24:24:0x90AFFF:4,
   drawtext=fontfile=windows/assets/Inter630.ttf:text='Capture Studio':fontsize=26:fontcolor=white:x=112:y=47,
   drawtext=fontfile=windows/assets/Inter450.ttf:text='720p   /   60 fps   /   48 kHz':fontsize=21:fontcolor=0xA9B6CB:x=w-72-tw:y=50,
   drawtext=fontfile=windows/assets/Inter630.ttf:text='AUDIO AND VIDEO SYNC':fontsize=22:fontcolor=0x90AFFF:x=(w-tw)/2:y=157,
   drawtext=fontfile=windows/assets/Inter630.ttf:timecode='00\:00\:00\:00':r=60:fontsize=108:fontcolor=white:x=(w-tw)/2:y=224,
   drawbox=100:437:1080:2:0x495362:fill,
   drawbox=638:383:4:110:0x6B7790:fill,
   drawbox=622:340:36:36:0x333C4E:fill,
   drawbox=622:340:36:36:0xC5F777:fill:enable='between(mod(n,60),30,35)',
   drawbox=638:383:4:110:0xC5F777:fill:enable='between(mod(n,60),30,35)',
   drawtext=fontfile=windows/assets/Inter630.ttf:text='The tone should start when the square turns green.':fontsize=29:fontcolor=white:x=(w-tw)/2:y=546,
   drawtext=fontfile=windows/assets/Inter450.ttf:text='One pulse per second    /    30 seconds total':fontsize=21:fontcolor=0xA9B6CB:x=(w-tw)/2:y=602[board];
   [board][1:v]overlay=x='96+18*mod(n-1,60)':y=398:shortest=1[out]" \
  -map '[out]' -map '2:a' -c:v libx264 -preset veryfast -crf 17 -threads 3 \
  -g 60 -sc_threshold 0 -pix_fmt yuv420p -c:a aac -ac 2 -b:a 128k \
  -movflags +faststart -metadata title="Capture Studio sync check" "$output"
