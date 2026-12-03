Fixed
- **Sound stays with the picture after a break at another frame rate.** A channel's adverts often run at
  another frame rate than its programmes (29.97 against 59.94). The live conversion kept the first rate it
  saw for the whole stream, so after such a break the picture came out up to two frames late, with the sound
  50 to 85 ms ahead until the channel was tuned again, and a channel tuned during an advert played its
  programmes at half their frame rate. Each picture now keeps its own time. Splices into and out of a break
  also start from a whole picture, with no damaged pictures in between (#1046).
