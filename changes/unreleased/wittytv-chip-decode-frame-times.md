Fixed
- **Picture and sound start together when the graphics chip decodes.** With Intel Quick Sync or VA-API decoding, a
  channel's tune-in, a film's start and every seek showed the first picture standing still for about 1.7 seconds
  while the sound played, out of step: FFmpeg placed the chip's pictures late on a constant frame rate and
  filled the gap with the first one. Pictures decoded on the chip now keep their own times.
