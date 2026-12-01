# The test card clip

`card.mp4`: 25 frames at 25 fps, 64×36, frame n solid red n×10, green
250−n×10, blue 0 (`video_decoder::card::numbered`), H.264 (yuv420p,
High profile, CRF 4, a keyframe every 5 frames: CRF 0 would be the lossless High 4:4:4 profile, which AVFoundation refuses as "Cannot Decode"), with a second of a 440 Hz
sine as AAC sound. Made with FFmpeg 9.0.2 (macOS, Homebrew):

```sh
ffmpeg -f lavfi -i "color=c=black:s=64x36:r=25:d=1,format=rgb24,geq=r='N*10':g='250-N*10':b=0" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=1" \
  -c:v libx264 -profile:v high -pix_fmt yuv420p -preset veryslow -crf 4 -g 5 \
  -c:a aac -b:a 64k -shortest -movflags +faststart card.mp4
```
