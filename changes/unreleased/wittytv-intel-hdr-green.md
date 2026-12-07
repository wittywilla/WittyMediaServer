Fixed
- **HDR films and channels are no longer green on Intel graphics in Docker.** The picture mapped from HDR on the
  graphics chip came back without its colour (Intel's Vulkan driver copied only the brightness of a two-plane
  picture). It now comes back as one RGBA plane and is turned into an ordinary picture by the processor, at the
  same speed.
