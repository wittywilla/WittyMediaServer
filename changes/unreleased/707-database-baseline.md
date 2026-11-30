Changed
- **Data from before 0.8.0 is refused, plainly.** The database now starts from 0.8.0-alpha's schema in one step
  instead of replaying every change since the first version. A data folder or a backup made before 0.8.0 isn't
  touched: the server says "This data was made by WittyMediaServer before 0.8.0. Install 0.8.5-alpha once and start
  it, so it brings everything up to date, then install 0.9." Data from 0.8.0 and later carries on as before (#707).
