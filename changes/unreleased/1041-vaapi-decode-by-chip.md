Fixed
- **Films an Intel or AMD chip can't decode start straight away.** On Linux, an AV1 or 10-bit HEVC film on
  a chip too old to decode it was still sent to the chip's decoder, failed its first try, and only then
  decoded on the processor. The server now asks the graphics driver (vainfo) what the chip decodes, and
  `wittymediaserver hardware` lists it (#1041).
