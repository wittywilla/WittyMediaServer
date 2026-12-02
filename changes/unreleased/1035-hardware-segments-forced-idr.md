Fixed
- **Quick Sync and NVENC cut segments where they should.** These two encoders made an ordinary picture, not
  a keyframe, of the keyframe asked for at every segment's start, so segments meant to be 4 seconds came out
  at 4.8 and seeking in a film converted on the graphics chip landed in the wrong place. They're now told to
  make real keyframes there (#1035).
