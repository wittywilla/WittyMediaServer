Fixed
- **Recordings and the guide** (#825). A recording whose title and sub-title made a file name too long for the disk
  looked for a free name for ever, holding its tuner; one whose file couldn't be written (folder gone, disk full)
  opened the channel again every few seconds to the end and was then marked done. A guide refresh that failed
  part way took most of the guide already there with it. Cancelling one airing of a series recording didn't last:
  it was scheduled again within minutes. Two guide entries that overlapped by a few minutes showed as one. While
  WittyTuner was restarting, each playing channel asked it about its stream hundreds of times a second. On
  Windows, "cancel and delete" of a running recording failed and left it marked done.
