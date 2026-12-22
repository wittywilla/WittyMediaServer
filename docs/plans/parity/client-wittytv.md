# Client Live TV rows for WittyTV

These are the Rust client's Live TV parity rows (WittyMediaClient `docs/PARITY.md`, branch `rust-rebuild`) that WittyTV's pages and the client's player must provide.

TimeGrid (SDUI session): rows {key, number string, name, logo, favourite, encrypted, dim}; cells {kind programme|gap, row, start, stop, title, sub, flags, picture}; logos and pictures are host picture ids or WittyTV's own routes; looks are theme roles; `shift` takes now.

Decision WittyTV D39: the guide, sets, channels, recordings and reminders become SDUI pages drawn by the shared Stage (a generic time-grid component in witty-screens, not yet built). The live player is the client's own, driven by WittyTV's routes (contract: shared note `wittytv-client-contract.md`).

Status: `todo` everywhere, because no SDUI guide exists yet. The web guide in `WittyTV/crates/wittytv/views/web/js` is the current implementation. Server rows are BIM ids in `built-in-modules.md` and RT4 ids in `routes-4.md`.

| ID | Client row | Feature (full text) | Rust owner | Server rows | Status | Note |
|---|---|---|---|---|---|---|
| CTV-001 | [506] | "We'll be right back" slate shown in the preview between programmes, with the next programme named | WittyTV SDUI page | BIM-047, BIM-356 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps; wms-pictures slate::a_slate_says_what_comes_next_on_its_picture; wms-modules modules::a_channel_plays_slates_and_films_by_the_clock |
| CTV-002 | [507] | Add a channel to a set from the guide (existing set or a new set with just that channel) | WittyTV SDUI page | BIM-107, RT4-105, RT4-110 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme |
| CTV-003 | [508] | Channel details sheet | WittyTV SDUI page | BIM-351, BIM-370, BIM-129, RT4-128 | done | WittyTV tests::pages_station::a_channel_page_shows_what_is_on_and_the_day |
| CTV-004 | [509] | Channel logos in the guide (server logos; shown when the look allows) and channel accent colour; locked channels marked | WittyTV SDUI page | BIM-357, BIM-371, BIM-023, RT4-111, RT4-127 | partial | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps, the_persons_guide_settings_are_followed; left: the channel accent colour, one-colour and plate logos and the name under the logo on guide rows |
| CTV-005 | [513] | Channel sets | WittyTV SDUI page | BIM-102, BIM-103, BIM-104, BIM-374, RT4-104 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-006 | [514] | Channel sets: choose which channels the guide shows (set picker lists sets with channel counts, "Shared" tag; the choice is remembered on this TV) | WittyTV SDUI page | BIM-106, BIM-376, RT4-104 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-007 | [515] | Channels per page | WittyTV SDUI page | BIM-376 | done | WittyTV tests::pages_guide::rows_come_in_pages_or_in_one_list |
| CTV-008 | [516] | Day jump: Now, earlier/later jumps, half an hour earlier or later, Today, Tomorrow, then the next 14 days by weekday | WittyTV SDUI page | BIM-327, BIM-011 | done | WittyTV tests::pages_guide::the_day_and_find_pages_offer_their_choices, the_page_draws_on_a_phone_a_desktop_and_a_television (the grid's edges move the hours) |
| CTV-009 | [517] | Dock of guide controls | WittyTV SDUI page | BIM-374, BIM-326 | done | WittyTV tests::pages_guide::the_page_draws_on_a_phone_a_desktop_and_a_television |
| CTV-010 | [518] | Edit a set's channels: search all channels by name or number, toggle each, reorder with up/down, remove | WittyTV SDUI page | BIM-108, BIM-378, BIM-150, RT4-108, RT4-109 | done | WittyTV tests::pages::sets_of_channels_are_kept_through_the_screens, a_sets_channels_are_put_in_order (search by name or number, a switch each, a Place each; D55) |
| CTV-011 | [519] | Edit channel lineup (admin) | WittyTV SDUI page | BIM-359, BIM-150 | done | WittyTV tests::pages_chan::the_simple_editor_makes_and_changes_a_channel; WittyTV tests::pages_station::a_library_channel_offers_its_editor_to_an_administrator_and_an_encrypted_one_no_watching |
| CTV-012 | [520] | Edit channel sets | WittyTV SDUI page | BIM-104, BIM-108, RT4-106, RT4-109 | done | WittyTV tests::pages::sets_of_channels_are_kept_through_the_screens, a_sets_channels_are_put_in_order (D55) |
| CTV-013 | [521] | Empty and error states with action | WittyTV SDUI page | BIM-384, BIM-369 | done | WittyTV tests::pages_guide::an_empty_guide_says_what_to_do, sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-014 | [523] | Favourite a channel (hold to make favourite, star marker); favourites set | WittyTV SDUI page | BIM-109, RT4-112, RT4-113, RT4-114 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows, menus_differ_by_person_channel_and_programme, the_commands_answer_and_do_their_work |
| CTV-015 | [524] | Filter and search the guide | WittyTV SDUI page | BIM-354, BIM-013 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows, a_genre_narrows_the_guide_to_the_hours_shown |
| CTV-016 | [526] | Find a channel: search by name or number; show only matching channels in the guide, or show every channel again | WittyTV SDUI page | BIM-354 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-017 | [528] | Guide actions for the highlighted programme: Watch full screen, Watch from the start (catch-up where allowed), Start over and Open the show/film (recorded titles), Record, Favourite (star), channel up/down, More info, Day | WittyTV SDUI page | BIM-345, BIM-129, BIM-160, BIM-162, BIM-109, BIM-351 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme, an_episode_leads_to_its_show |
| CTV-018 | [529] | Guide channel sets | WittyTV SDUI page | BIM-102, BIM-106, BIM-108, BIM-374, RT4-104 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-019 | [530] | Guide dock (controls row): Look, Day, Channels, Filter, Recordings (profile permitting), Record (profile permitting), Legend; colour keys A–D on teletext-style looks | WittyTV SDUI page | BIM-374, BIM-353 | partial | WittyTV tests::pages_guide::the_page_draws_on_a_phone_a_desktop_and_a_television (the controls are a Dock with the key hints); left: the colour keys |
| CTV-020 | [531] | Guide gap and back-soon pages | WittyTV SDUI page | BIM-047, BIM-356, BIM-011 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps; wms-pictures slate::a_slate_says_what_comes_next_on_its_picture; wms-modules modules::a_channel_plays_slates_and_films_by_the_clock |
| CTV-021 | [532] | Guide hero panel for the highlighted programme: channel number, logo, name; title, sub-title, year, genre, rating and HD/ATSC/clear tags; "when" with progress bar and time left; next programme; description; encryption and notices | WittyTV SDUI page | BIM-335, BIM-381, BIM-012 | partial | WittyTV tests::pages_guide::the_page_draws_on_a_phone_a_desktop_and_a_television, an_episode_leads_to_its_show; left: the year, genre, rating, tags and description on the panel (More info has them) |
| CTV-022 | [534] | Guide look (themes) | WittyTV SDUI page | BIM-329, BIM-330, BIM-331, BIM-332, BIM-333 | done | WittyTV tests::pages_guide::the_page_is_drawn_in_the_persons_look; WittyTV guide_look::tests::every_choice_has_its_name_in_the_grid; needs a server that passes a source's `options` on (module-setup-steps) |
| CTV-023 | [535] | Guide messages: no channels yet (admin prompt to make channels from library or add tuner/IPTV); "No favourites yet: hold Select…"; "No channels match…"; toast after actions | WittyTV SDUI page | BIM-384, BIM-369, BIM-109 | done | WittyTV tests::pages_guide::an_empty_guide_says_what_to_do, sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-024 | [536] | Guide paging | WittyTV SDUI page | BIM-376 | done | WittyTV tests::pages_guide::rows_come_in_pages_or_in_one_list |
| CTV-025 | [537] | Guide paging: page of 25, 50, 75 or 100 channels, or all channels in one list | WittyTV SDUI page | BIM-376 | done | WittyTV tests::pages_guide::rows_come_in_pages_or_in_one_list |
| CTV-026 | [538] | Guide paging: previous/next page buttons when paging is on | WittyTV SDUI page | BIM-376 | done | WittyTV tests::pages_guide::rows_come_in_pages_or_in_one_list |
| CTV-027 | [540] | Guide search, Go to channel by number (channel not in current set offers to show all channels), filter by words, sets, and Channels menu (Sets, Find, Go, Edit channels) | WittyTV SDUI page | BIM-375, BIM-354, BIM-106 | done | WittyTV tests::pages_guide::sets_favourites_find_and_number_jumps_choose_the_rows |
| CTV-028 | [541] | Half-hour and day movement | WittyTV SDUI page | BIM-327 | done | WittyTV tests::pages_guide::the_day_and_find_pages_offer_their_choices, the_page_draws_on_a_phone_a_desktop_and_a_television (the grid's edges move the hours) |
| CTV-029 | [542] | Hold Select menu on a cell | WittyTV SDUI page | BIM-351, BIM-110, BIM-160, BIM-162, BIM-109, BIM-107 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme |
| CTV-030 | [543] | Last channel remembered and go back | client player | none | todo | client player: remembers last channel |
| CTV-031 | [544] | Live audio and subtitle tracks | client player | BIM-347, BIM-346 | todo | client player: tracks and quality |
| CTV-032 | [545] | Live channel stops when leaving the guide for Home | client player | RT4-123, BIM-130 | todo | client player: tune/leave/timeline |
| CTV-033 | [546] | Live picture guard | client player | none | todo | client player: picture guard |
| CTV-034 | [551] | Live TV limits | WittyTV SDUI page | BIM-014, BIM-015, RT4-143 | done | WittyTV tests::pages_tvset::a_profile_can_be_kept_from_library_channels_or_tuner_channels |
| CTV-035 | [552] | Live TV on Apple TV without a web guide | WittyTV SDUI page | none | done | WittyTV tests::pages_guide::the_page_draws_on_a_phone_a_desktop_and_a_television |
| CTV-036 | [553] | Live TV tab and tuner settings | WittyTV SDUI page | BIM-372, BIM-373, BIM-190, BIM-191, BIM-192, RT4-118, RT4-119 | done | WittyTV tests::pages_tvset::the_tv_settings_page_sets_what_plain_rows_cant; WittyTV tests::pages_notice::the_tv_settings_page_has_its_sections (tuner settings are WittyTuner's) |
| CTV-037 | [554] | Long-press / context menu on a guide programme: Watch now, Watch from the start, Remind me or Remove the reminder, Record this, Record every airing, Add to favourites or Remove, Add to set | WittyTV SDUI page | BIM-351, BIM-110, BIM-160, BIM-162, BIM-109, BIM-107 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme |
| CTV-038 | [555] | Manage my channel sets: New set, Edit (name, channels, share with everyone on this server if allowed), move sets up/down, Delete (confirm; shared sets vanish for everyone) | WittyTV SDUI page | BIM-102, BIM-103, BIM-104, BIM-108, RT4-105, RT4-107 | done | WittyTV tests::pages::sets_of_channels_are_kept_through_the_screens (a set has its place in the list, shared or not) |
| CTV-039 | [556] | More-info sheet for a TV programme: Watch now, Watch from the start, Record, Remind me / Remove reminder, Open its item page, Add to / Remove from Watch later, open a person's page, play a trailer, other airings (channel) | WittyTV SDUI page | BIM-156, BIM-350, BIM-157, BIM-110, BIM-160 | partial | WittyTV tests::pages_prog::a_programme_page_says_what_the_guide_knows; left: Watch later (no host call for it), a person's page, trailers, and the item page of a tuner programme |
| CTV-040 | [557] | Per-profile Live TV controls: Live TV on/off, channels made from this server's libraries, antenna/cable/internet TV channels | WittyTV SDUI page | BIM-014, RT4-143 | done | WittyTV tests::pages_tvset::a_profile_can_be_kept_from_library_channels_or_tuner_channels |
| CTV-041 | [559] | Play/Pause on the remote in the guide starts watching the highlighted channel | WittyTV SDUI page | BIM-340, RT4-133 | todo | key on the guide page; hands off to the player |
| CTV-042 | [560] | Programme guide grid | WittyTV SDUI page | BIM-326, BIM-327, BIM-328, BIM-011 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps, only_the_window_asked_for_is_answered, the_page_draws_on_a_phone_a_desktop_and_a_television |
| CTV-043 | [561] | Programme more info | WittyTV SDUI page | BIM-156, BIM-350, BIM-157, RT4-128 | partial | WittyTV tests::pages_prog::a_programme_page_says_what_the_guide_knows; left: Watch later (no host call for it), a person's page, trailers, and the item page of a tuner programme |
| CTV-044 | [562] | Programme reminders | WittyTV SDUI page | BIM-110, BIM-111, BIM-112, BIM-380, RT4-115, RT4-116, RT4-117 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme, the_commands_answer_and_do_their_work |
| CTV-045 | [563] | Record a programme | WittyTV SDUI page | BIM-160, BIM-161, BIM-167 | done | WittyTV tests::pages_prog::each_person_is_offered_only_what_works; WittyTV tests::recordings::the_recording_options_form_records_once_or_every_airing; WittyTV tests::pages_rec::series_are_listed_changed_and_deleted_through_the_screens |
| CTV-046 | [564] | Record a series | WittyTV SDUI page | BIM-162, BIM-163, BIM-164, BIM-165, BIM-166 | done | WittyTV tests::pages_prog::each_person_is_offered_only_what_works; WittyTV tests::recordings::the_recording_options_form_records_once_or_every_airing; WittyTV tests::pages_rec::series_are_listed_changed_and_deleted_through_the_screens |
| CTV-047 | [565] | Record confirm options for a programme: Record this, Record every airing, Remind me | WittyTV SDUI page | BIM-352, BIM-160, BIM-162, BIM-110 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme |
| CTV-048 | [566] | Recording a programme | WittyTV SDUI page | BIM-352, BIM-160, BIM-161, BIM-162, BIM-163, BIM-164 | done | WittyTV tests::pages_prog::each_person_is_offered_only_what_works; WittyTV tests::recordings::the_recording_options_form_records_once_or_every_airing; WittyTV tests::pages_rec::series_are_listed_changed_and_deleted_through_the_screens |
| CTV-049 | [567] | Recordings | WittyTV SDUI page | BIM-374, BIM-326 | done | WittyTV tests::pages_rec::each_recording_says_its_state_in_words, recordings_are_cancelled_and_deleted_through_the_screens |
| CTV-050 | [568] | Recordings and series from live TV | WittyTV SDUI page | BIM-353, BIM-168, BIM-129 | done | WittyTV tests::pages_rec::series_are_listed_changed_and_deleted_through_the_screens; from the player: views/dev/drive.mjs 'More info opens over the picture, leads to recording and the recordings, and closes' |
| CTV-051 | [569] | Recordings list | WittyTV SDUI page | BIM-168, BIM-167, BIM-353 | done | WittyTV tests::pages_rec::each_recording_says_its_state_in_words, recordings_are_cancelled_and_deleted_through_the_screens |
| CTV-052 | [570] | Recordings list | WittyTV SDUI page | BIM-168, BIM-167, BIM-353 | done | WittyTV tests::pages_rec::each_recording_says_its_state_in_words, recordings_are_cancelled_and_deleted_through_the_screens |
| CTV-053 | [571] | Remind me / remove reminder on a programme; reminded programmes marked in the grid | WittyTV SDUI page | BIM-110, BIM-112, BIM-380 | done | WittyTV tests::pages_guide::menus_differ_by_person_channel_and_programme, the_commands_answer_and_do_their_work |
| CTV-054 | [576] | TV guide | WittyTV SDUI page | BIM-326, BIM-355 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps, only_the_window_asked_for_is_answered, the_page_draws_on_a_phone_a_desktop_and_a_television |
| CTV-055 | [577] | TV guide grid | WittyTV SDUI page | BIM-326, BIM-327, BIM-011 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps, only_the_window_asked_for_is_answered, the_page_draws_on_a_phone_a_desktop_and_a_television |
| CTV-056 | [578] | TV guide grid (Apple TV): channels as rows, programmes across by time, time header, Earlier/Later edges move the time by half an hour, page up and down through channels | WittyTV SDUI page | BIM-326, BIM-328 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps, only_the_window_asked_for_is_answered, the_page_draws_on_a_phone_a_desktop_and_a_television |
| CTV-057 | CSP-048 (153) | Channel sets shared with every profile on the server | WittyTV SDUI page | BIM-103 | done | WittyTV 4651b9e: tests::pages::sets_of_channels_are_kept_through_the_screens (Share with everyone, admin only); pages /tv/sets and /tv/sets/{item} |
| CTV-058 | CSP-055 (759) | Live TV settings: channel sets, channels per page, Look (theme, preview, logos) | WittyTV SDUI page | BIM-333, BIM-373, BIM-329, BIM-336 | done | WittyTV 4651b9e: the `wittytv-guide` settings page (Look, Rows and time incl. channels per page, Preview, logos) and the SDUI sets page; tests::pages::the_screens_file_is_valid, sets_of_channels_are_kept_through_the_screens |
| CTV-059 | CSP-061 (773) | Recording options (keep, start early, end late) | WittyTV SDUI page | BIM-352, BIM-161, BIM-164 | done | WittyTV 4651b9e: page /tv/record/{item}, Form op wittytv:record; tests::recordings::the_recording_options_form_records_once_or_every_airing, tests::pages::the_series_only_recording_options_show_for_every_airing |
| CTV-060 | CSP-090 (970) | Record a programme: start early and finish late (on time, or padding minutes) | WittyTV SDUI page | BIM-352, BIM-160, BIM-161 | done | WittyTV 4651b9e: same form as CTV-059 (On time or 1 to 60 minutes early and late); tests::recordings::the_recording_options_form_records_once_or_every_airing |
| CTV-061 | (BIM-336) | The guide's preview: the highlighted channel live and muted in the hero, the back-soon slate in a gap | client player + SDUI | BIM-336, BIM-047 | done | WittyTV tests::pages_guide::rows_hold_their_window_with_gaps; WittyTV tests::pages_guide::the_page_is_drawn_in_the_persons_look; WittyTV guide_look::tests::every_choice_has_its_name_in_the_grid; needs a server that passes a source's `options` on (module-setup-steps) |

## Checked

Exact duplicates (same text, one row is enough):
- [567] duplicates [517] (dock of guide controls).
- [570] duplicates [569] (recordings list).

Overlapping rows (one SDUI feature covers several rows; build once):
- Guide grid: [560], [576], [577], [578].
- Sets: [513], [514], [529]; set editing: [518], [520], [555].
- Paging: [515], [536], [537], [538].
- Day and time jumps: [516], [541].
- Search and find: [524], [526], [540].
- Programme menus and sheets: [542], [554], [528]; [556], [561].
- Empty states: [521], [535].
- Reminders: [562], [571].
- Recording: [563], [564], [565], [566]; list: [568], [569], [570].

Not (wholly) WittyTV's:
- [552]: Apple TV native guide with a QR card. Moot under D39; the SDUI guide replaces it. Nothing to build.
- [553]: the tuner and antenna/cable settings belong to the WittyTuner module; WittyTV owns only its own TV settings.
- [551], [557]: per-profile Live TV on/off and limits are the core profile limits page (RT4-143); WittyTV only filters channels by those limits.
- [576]: the Live TV tab in the app shell belongs to the client; WittyTV supplies the guide page inside it.
- [543], [544], [545], [546]: the client player's own behaviour (WittyTV only supplies routes).
