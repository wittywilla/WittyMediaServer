Changed
- **Account numbers are never reused.** A removed account's number is never given to an account made later. The
  database rebuilds its accounts table once, on the first start of this version, keeping every account, profile and
  what belongs to them.
