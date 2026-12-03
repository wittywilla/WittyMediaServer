Fixed
- **Intel chips that can't keep to a bitrate are found at the start.** On Intel chips that encode only in
  low-power mode (N5105 and similar NAS chips, Arc, Core Ultra) without the HuC firmware, a stream with a
  bitrate limit, away from home or at a quality chosen in the player, failed on the chip and then went on with
  the processor. The hardware test now tries a bitrate limit too: such streams use the next encoder or the
  processor from the start, and Settings and `wittymediaserver hardware` say why, with the fix
  (`i915.enable_guc=2` on the host) (#1039).
