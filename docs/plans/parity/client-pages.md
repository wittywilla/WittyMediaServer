# Client parity rows the server's pages provide

The Rust client draws every server page generically (witty-screens), so these features of the 0.9 apps come from server
pages. Source: WittyMediaClient docs/PARITY.md, first-pass audit of 2026-12-18 (the number is the client's row). Rows owned
elsewhere are listed so nothing is lost, and were passed to their owner.

| ID | Client row | Area | What | Rust owner | Page | Status | Rust tests |
|---|---|---|---|---|---|---|---|
| CSP-001 | 91 | Accounts and profiles | Activity report for a managed profile | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (profiles/<id> Today tab: screen time today and extra time; the two weeks of what they watched and what was refused aren't kept by the Rust server yet) |
| CSP-002 | 92 | Accounts and profiles | Add a profile: profile kinds Kids, Guest or Adult (Adult and Guest need an admin | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-003 | 93 | Accounts and profiles | Administrator requires a look or theme | server | profiles/…, you/… | todo | |
| CSP-004 | 94 | Accounts and profiles | Age limit "What they may watch": age levels from the rating list; toggle "Also s | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (ages from the ratings boards of the ratings country; also unrated) |
| CSP-005 | 95 | Accounts and profiles | Age limit for a profile | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-006 | 100 | Accounts and profiles | Collections rule for a profile | server | profiles/…, you/… | partial | Titles and collections already named in a profile's limits are kept and counted on What they see; choosing collections waits for collections in the Rust server |
| CSP-007 | 101 | Accounts and profiles | Collections rule: each manual collection is cycled between "By their rating", "A | server | profiles/…, you/… | partial | As CSP-006: per-collection By their rating / Always / Never waits for collections in the Rust server |
| CSP-008 | 103 | Accounts and profiles | Different age for some kinds (films, TV shows, games, music, books): same as eve | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-009 | 104 | Accounts and profiles | Display name and username | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: a_you_command_is_about_the_person_asking; crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-010 | 105 | Accounts and profiles | Forget a profile's history | server | profiles/…, you/… | partial | Not built: the Rust server keeps no watch report for a profile, so there is nothing to forget yet (account feature missing) |
| CSP-011 | 106 | Accounts and profiles | Hide genres, or show only chosen genres (lists of genres on this server; include | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (hide or keep only genres, typed with commas; the server has no list of its genres to pick from yet) |
| CSP-012 | 107 | Accounts and profiles | Hide or keep genres for a profile | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (typed list; no genre list to pick from yet) |
| CSP-013 | 108 | Accounts and profiles | Hide videos with chosen tags (comma-separated) | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-014 | 109 | Accounts and profiles | Import a theme file (ZIP) | server | profiles/…, you/… | todo | |
| CSP-015 | 113 | Accounts and profiles | Looks and themes for profile or everyone | server | profiles/…, you/… | todo | |
| CSP-016 | 114 | Accounts and profiles | Manage household profiles (adults) | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: the_profiles_pages_are_for_those_who_look_after_others; crates/wms-http/tests/you_screens.rs: a_profile_command_checks_who_may_act |
| CSP-017 | 115 | Accounts and profiles | Manage other profiles (add, rename, picture, password, delete) | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-018 | 116 | Accounts and profiles | Name and picture: edit profile display name, sign-in username and picture | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end; crates/wms-http/tests/you_screens.rs: a_you_command_is_about_the_person_asking |
| CSP-019 | 117 | Accounts and profiles | Parental controls: screen-time limits and time extension | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (rules and a parent giving more time work; asking a parent on the child's device with the parents' PIN isn't in the Rust server yet) |
| CSP-020 | 118 | Accounts and profiles | Parental limits page | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (limits page for parents works; changing limits on the child's own device with the PIN isn't in the Rust server yet) |
| CSP-021 | 119 | Accounts and profiles | Parents' PIN | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: secrets_never_reach_a_page (profiles/all, a secret control) |
| CSP-022 | 120 | Accounts and profiles | Parents' PIN | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: secrets_never_reach_a_page |
| CSP-023 | 122 | Accounts and profiles | Password (adult) or Password or PIN (kids/guest): set a new one; kids and guest  | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (typed twice; Remove it for Kids and Guest) |
| CSP-024 | 123 | Accounts and profiles | Personal colours | server | profiles/…, you/… | todo | |
| CSP-025 | 125 | Accounts and profiles | Profile kinds | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: the_profiles_pages_are_for_those_who_look_after_others |
| CSP-026 | 126 | Accounts and profiles | Profile limits by age and kind | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-027 | 127 | Accounts and profiles | Profile limits: exceptions per title | server | profiles/…, you/… | partial | Titles always or never allowed are kept and counted; adding them needs a title search, which the Rust server doesn't have yet |
| CSP-028 | 128 | Accounts and profiles | Profile limits: libraries, collections and tags | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (libraries and tags; collections wait for collections in the Rust server) |
| CSP-029 | 129 | Accounts and profiles | Profile limits: what they can do | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-030 | 130 | Accounts and profiles | Profile limits: what they see (age) | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-031 | 131 | Accounts and profiles | Profile name and username | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end; crates/wms-http/tests/you_screens.rs: a_you_command_is_about_the_person_asking |
| CSP-032 | 132 | Accounts and profiles | Profile name, username and picture | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-033 | 133 | Accounts and profiles | Profile page: name and picture, password or PIN, limits (What they see, What the | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-034 | 134 | Accounts and profiles | Profile picture | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: a_you_command_is_about_the_person_asking; crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-035 | 136 | Accounts and profiles | Profile picture chosen from a picture set and colour (star, shape etc.) in place | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: a_you_command_is_about_the_person_asking (15 shapes, 8 colours, or the first letter; kids and guests change their own profile name when their limits allow) |
| CSP-036 | 137 | Accounts and profiles | Profile report | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (today only; the two-week report isn't kept by the Rust server yet) |
| CSP-037 | 138 | Accounts and profiles | Profile report and extra time | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (extra time works; the two-week report isn't kept yet) |
| CSP-038 | 139 | Accounts and profiles | Profile screen time | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-039 | 141 | Accounts and profiles | Profiles and what they can do | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-040 | 142 | Accounts and profiles | Profiles list (People): every profile for an admin, or the Kids profiles a paren | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: the_profiles_pages_are_for_those_who_look_after_others |
| CSP-041 | 143 | Accounts and profiles | Remove profile with confirmation (watch history deleted, cannot be undone) | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (confirm says their watch history is deleted and it can't be undone) |
| CSP-042 | 144 | Accounts and profiles | Save or undo limit changes (Save bar appears only when changed; "Undo these chan | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (each limits form has Save limits and Undo these changes) |
| CSP-043 | 145 | Accounts and profiles | Screen time and bedtime limits for profiles | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-044 | 147 | Accounts and profiles | Screen time: daily allowance for school days (Mon–Fri) and weekends, with step b | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-045 | 148 | Accounts and profiles | Screen-time allowance | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-046 | 151 | Accounts and profiles | See and sign out sign-in devices | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications |
| CSP-047 | 152 | Accounts and profiles | Set your own picture (shown on Who's watching and around the app); nothing is up | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: a_you_command_is_about_the_person_asking |
| CSP-048 | 153 | Accounts and profiles | Shared channel sets with every profile on the server | module WittyTV | profiles/…, you/… | todo | |
| CSP-049 | 163 | Accounts and profiles | Theme maker | server | profiles/…, you/… | todo | |
| CSP-050 | 164 | Accounts and profiles | Watch Report for a profile (last two weeks): screen time today, give extra time  | server | profiles/…, you/… | partial | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end (screen time today and extra time; the last two weeks aren't kept by the Rust server yet) |
| CSP-051 | 165 | Accounts and profiles | What they can do: per-feature switches (installing modules, settings, libraries  | server | profiles/…, you/… | done | crates/wms-http/tests/you_screens.rs: looking_after_a_kids_profile_end_to_end |
| CSP-052 | 744 | Settings | Activity (background tasks) | server |  | done | crates/wms-http/tests/admin_screens.rs: work_in_the_background_is_followed_and_stopped_from_its_page (page `admin/tasks`) |
| CSP-053 | 754 | Settings | Layout settings and modules | server |  | todo | |
| CSP-054 | 755 | Settings | Legal notices | server | admin/health (legal) | done | crates/wms-http/tests/you_screens.rs: the_legal_page_and_the_notices_are_on_health (admin/health, Legal tab) |
| CSP-055 | 759 | Settings | Live TV settings: channel sets, channels per page, Look (theme, preview, logos), | module WittyTV |  | todo | |
| CSP-056 | 760 | Settings | Logs and diagnoser pages on the server | rust-system | admin/logs, admin/health | done | crates/wms-http/tests/admin_screens.rs: every_page_renders_for_an_administrator_and_passes_the_page_checker, tabs_say_which_is_open_and_draw_only_it, the_log_bundle_is_a_download |
| CSP-057 | 765 | Settings | Notices | server | admin/health (notices) | partial | crates/wms-http/tests/you_screens.rs: the_legal_page_and_the_notices_are_on_health (the short notices, what was agreed at setup, and the owner's own notice and contact all work; each person chooses for themself whether they're spelled out, `legalNotes`, which the apps still have to read: SET-221) |
| CSP-058 | 766 | Settings | Notification choices | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications |
| CSP-059 | 767 | Settings | Notifications: choose kinds | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications |
| CSP-060 | 768 | Settings | Personal colour picker on phone, tablet and Mac: system colour picker per colour | server |  | todo | |
| CSP-061 | 773 | Settings | Recording options (keep, start early, end late) | module WittyTV |  | todo | |
| CSP-062 | 781 | Settings | Server settings on the server's website | server |  | todo | |
| CSP-063 | 789 | Settings | Show or hide settings TV-only rows | sdk |  | todo | |
| CSP-064 | 790 | Settings | Signed-in devices | server | you/devices | done | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications |
| CSP-065 | 798 | Settings | Version tag | server |  | todo | |
| CSP-066 | 801 | Settings | Your colours (personal theme colours): change any theme colour just for you, gro | server |  | todo | |
| CSP-067 | 830 | Notifications | Bell list | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: every_you_page_renders_for_each_kind_of_account_and_passes_the_checker (you/notifications) |
| CSP-068 | 831 | Notifications | Choose what you are told about | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications |
| CSP-069 | 832 | Notifications | Clear one notification | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: every_you_page_renders_for_each_kind_of_account_and_passes_the_checker (each row has Clear) |
| CSP-070 | 834 | Notifications | Mark notifications read | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications |
| CSP-071 | 837 | Notifications | Notifications list | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: every_you_page_renders_for_each_kind_of_account_and_passes_the_checker |
| CSP-072 | 838 | Notifications | Notifications page | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: every_you_page_renders_for_each_kind_of_account_and_passes_the_checker |
| CSP-073 | 839 | Notifications | Notifications tab | server | you/notifications, admin/notifications | done | crates/wms-http/tests/you_screens.rs: every_you_page_renders_for_each_kind_of_account_and_passes_the_checker |
| CSP-074 | 899 | Away from home | Code for a TV away from home | server | admin/connect, you/devices | done | crates/wms-http/tests/you_screens.rs: devices_away_from_home_are_invited_listed_and_removed (a QR code and link for a device away from home) |
| CSP-075 | 907 | Away from home | Invite a device | server | admin/connect, you/devices | done | crates/wms-http/tests/you_screens.rs: devices_away_from_home_are_invited_listed_and_removed |
| CSP-076 | 914 | Away from home | Remote access devices list | server | admin/connect, you/devices | done | crates/wms-http/tests/you_screens.rs: devices_away_from_home_are_invited_listed_and_removed |
| CSP-077 | 915 | Away from home | Remove a device from away access | server | admin/connect, you/devices | done | crates/wms-http/tests/you_screens.rs: devices_away_from_home_are_invited_listed_and_removed |
| CSP-078 | 75 | Sign-in | Get a TV sign-in invite from a phone | server | admin/connect, you/devices | partial | crates/wms-http/tests/you_screens.rs: your_devices_and_your_notifications (the TV shows a code and a phone signs it in; a code made on the phone to type on the TV isn't in the Rust server: an invitation link or QR code does it instead) |
| CSP-079 | 936 | Diagnostics | Section failed with Retry | sdk |  | todo | |
| CSP-080 | 22 | Connect | Create an invite link for another device | server | admin/connect, you/devices | done | crates/wms-http/tests/you_screens.rs: devices_away_from_home_are_invited_listed_and_removed |
| CSP-081 | 829 | Accessibility | Touch-sized targets | sdk |  | todo | |
| CSP-082 | 865 | System integration | Logo for light or dark look | server |  | todo | |
| CSP-083 | 941 | Other | Activity button showing the server's background work (scans and other jobs) with | server |  | partial | crates/wms-http/tests/admin_screens.rs: work_in_the_background_is_followed_and_stopped_from_its_page (page `admin/tasks`); the button in the apps' own frame opens it once the menu offers it |
| CSP-084 | 942 | Other | Activity settings shortcut for administrators (opens the server's activity page) | server |  | done | crates/wms-http/tests/admin_screens.rs: work_in_the_background_is_followed_and_stopped_from_its_page (page `admin/tasks`), first under Looking after the server in `admin/settings` |
| CSP-085 | 943 | Other | Activity sheet with "Now" and "History" tabs | server |  | partial | crates/wms-http/tests/admin_screens.rs: work_in_the_background_is_followed_and_stopped_from_its_page (page `admin/tasks`); now and recent; the long history waits for the task-history branch |
| CSP-086 | 945 | Other | Alert and notice close action | sdk |  | todo | |
| CSP-087 | 948 | Other | Apple TV screens without a web view | sdk |  | todo | |
| CSP-088 | 955 | Other | Footer with server version number and stage tag (e.g. pre-release badge) and leg | server |  | todo | |
| CSP-089 | 966 | Other | Pause, Resume and Cancel buttons on a running task | server |  | partial | crates/wms-http/tests/admin_screens.rs: work_in_the_background_is_followed_and_stopped_from_its_page (page `admin/tasks`); Cancel; pause and resume wait for the task-history branch |
| CSP-090 | 970 | Other | Record a programme: start early and finish late (On time, or padding minutes); r | module WittyTV |  | todo | |
| CSP-091 | 980 | Other | Settings and You are one menu entry at the end; hidden entries follow the househ | server |  | todo | |
| CSP-092 | 984 | Other | Try again and "Scan again" on failed history items, with the error and suggested | server |  | todo | |
