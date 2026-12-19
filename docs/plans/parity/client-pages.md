# Client parity rows the server's pages provide

The Rust client draws every server page generically (witty-screens), so these features of the 0.9 apps come from server
pages. Source: WittyMediaClient docs/PARITY.md, first-pass audit of 2026-12-18 (the number is the client's row). Rows owned
elsewhere are listed so nothing is lost, and were passed to their owner.

| ID | Client row | Area | What | Owner | Page | Status | Rust tests |
|---|---|---|---|---|---|---|---|
| CSP-001 | 91 | Accounts and profiles | Activity report for a managed profile | rust-system | profiles/…, you/… | todo | |
| CSP-002 | 92 | Accounts and profiles | Add a profile: profile kinds Kids, Guest or Adult (Adult and Guest need an admin | rust-system | profiles/…, you/… | todo | |
| CSP-003 | 93 | Accounts and profiles | Administrator requires a look or theme | core | profiles/…, you/… | todo | |
| CSP-004 | 94 | Accounts and profiles | Age limit "What they may watch": age levels from the rating list; toggle "Also s | rust-system | profiles/…, you/… | todo | |
| CSP-005 | 95 | Accounts and profiles | Age limit for a profile | rust-system | profiles/…, you/… | todo | |
| CSP-006 | 100 | Accounts and profiles | Collections rule for a profile | rust-system | profiles/…, you/… | todo | |
| CSP-007 | 101 | Accounts and profiles | Collections rule: each manual collection is cycled between "By their rating", "A | rust-system | profiles/…, you/… | todo | |
| CSP-008 | 103 | Accounts and profiles | Different age for some kinds (films, TV shows, games, music, books): same as eve | rust-system | profiles/…, you/… | todo | |
| CSP-009 | 104 | Accounts and profiles | Display name and username | rust-system | profiles/…, you/… | todo | |
| CSP-010 | 105 | Accounts and profiles | Forget a profile's history | rust-system | profiles/…, you/… | todo | |
| CSP-011 | 106 | Accounts and profiles | Hide genres, or show only chosen genres (lists of genres on this server; include | rust-system | profiles/…, you/… | todo | |
| CSP-012 | 107 | Accounts and profiles | Hide or keep genres for a profile | rust-system | profiles/…, you/… | todo | |
| CSP-013 | 108 | Accounts and profiles | Hide videos with chosen tags (comma-separated) | rust-system | profiles/…, you/… | todo | |
| CSP-014 | 109 | Accounts and profiles | Import a theme file (ZIP) | core | profiles/…, you/… | todo | |
| CSP-015 | 113 | Accounts and profiles | Looks and themes for profile or everyone | core | profiles/…, you/… | todo | |
| CSP-016 | 114 | Accounts and profiles | Manage household profiles (adults) | rust-system | profiles/…, you/… | todo | |
| CSP-017 | 115 | Accounts and profiles | Manage other profiles (add, rename, picture, password, delete) | rust-system | profiles/…, you/… | todo | |
| CSP-018 | 116 | Accounts and profiles | Name and picture: edit profile display name, sign-in username and picture | rust-system | profiles/…, you/… | todo | |
| CSP-019 | 117 | Accounts and profiles | Parental controls: screen-time limits and time extension | rust-system | profiles/…, you/… | todo | |
| CSP-020 | 118 | Accounts and profiles | Parental limits page | rust-system | profiles/…, you/… | todo | |
| CSP-021 | 119 | Accounts and profiles | Parents' PIN | rust-system | profiles/…, you/… | partial | crates/wms-http/tests/admin_screens.rs: a_secret_never_reaches_a_page_and_left_empty_is_kept (admin/settings PIN as a secret control; profiles/you pages not built yet) |
| CSP-022 | 120 | Accounts and profiles | Parents' PIN | rust-system | profiles/…, you/… | todo | |
| CSP-023 | 122 | Accounts and profiles | Password (adult) or Password or PIN (kids/guest): set a new one; kids and guest  | rust-system | profiles/…, you/… | todo | |
| CSP-024 | 123 | Accounts and profiles | Personal colours | core | profiles/…, you/… | todo | |
| CSP-025 | 125 | Accounts and profiles | Profile kinds | rust-system | profiles/…, you/… | todo | |
| CSP-026 | 126 | Accounts and profiles | Profile limits by age and kind | rust-system | profiles/…, you/… | todo | |
| CSP-027 | 127 | Accounts and profiles | Profile limits: exceptions per title | rust-system | profiles/…, you/… | todo | |
| CSP-028 | 128 | Accounts and profiles | Profile limits: libraries, collections and tags | rust-system | profiles/…, you/… | todo | |
| CSP-029 | 129 | Accounts and profiles | Profile limits: what they can do | rust-system | profiles/…, you/… | todo | |
| CSP-030 | 130 | Accounts and profiles | Profile limits: what they see (age) | rust-system | profiles/…, you/… | todo | |
| CSP-031 | 131 | Accounts and profiles | Profile name and username | rust-system | profiles/…, you/… | todo | |
| CSP-032 | 132 | Accounts and profiles | Profile name, username and picture | rust-system | profiles/…, you/… | todo | |
| CSP-033 | 133 | Accounts and profiles | Profile page: name and picture, password or PIN, limits (What they see, What the | rust-system | profiles/…, you/… | todo | |
| CSP-034 | 134 | Accounts and profiles | Profile picture | rust-system | profiles/…, you/… | todo | |
| CSP-035 | 136 | Accounts and profiles | Profile picture chosen from a picture set and colour (star, shape etc.) in place | rust-system | profiles/…, you/… | todo | |
| CSP-036 | 137 | Accounts and profiles | Profile report | rust-system | profiles/…, you/… | todo | |
| CSP-037 | 138 | Accounts and profiles | Profile report and extra time | rust-system | profiles/…, you/… | todo | |
| CSP-038 | 139 | Accounts and profiles | Profile screen time | rust-system | profiles/…, you/… | todo | |
| CSP-039 | 141 | Accounts and profiles | Profiles and what they can do | rust-system | profiles/…, you/… | todo | |
| CSP-040 | 142 | Accounts and profiles | Profiles list (People): every profile for an admin, or the Kids profiles a paren | rust-system | profiles/…, you/… | todo | |
| CSP-041 | 143 | Accounts and profiles | Remove profile with confirmation (watch history deleted, cannot be undone) | rust-system | profiles/…, you/… | todo | |
| CSP-042 | 144 | Accounts and profiles | Save or undo limit changes (Save bar appears only when changed; "Undo these chan | rust-system | profiles/…, you/… | todo | |
| CSP-043 | 145 | Accounts and profiles | Screen time and bedtime limits for profiles | rust-system | profiles/…, you/… | todo | |
| CSP-044 | 147 | Accounts and profiles | Screen time: daily allowance for school days (Mon–Fri) and weekends, with step b | rust-system | profiles/…, you/… | todo | |
| CSP-045 | 148 | Accounts and profiles | Screen-time allowance | rust-system | profiles/…, you/… | todo | |
| CSP-046 | 151 | Accounts and profiles | See and sign out sign-in devices | rust-system | profiles/…, you/… | todo | |
| CSP-047 | 152 | Accounts and profiles | Set your own picture (shown on Who's watching and around the app); nothing is up | rust-system | profiles/…, you/… | todo | |
| CSP-048 | 153 | Accounts and profiles | Shared channel sets with every profile on the server | module: WittyTV | profiles/…, you/… | todo | |
| CSP-049 | 163 | Accounts and profiles | Theme maker | core | profiles/…, you/… | todo | |
| CSP-050 | 164 | Accounts and profiles | Watch Report for a profile (last two weeks): screen time today, give extra time  | rust-system | profiles/…, you/… | todo | |
| CSP-051 | 165 | Accounts and profiles | What they can do: per-feature switches (installing modules, settings, libraries  | rust-system | profiles/…, you/… | todo | |
| CSP-052 | 744 | Settings | Activity (background tasks) | core |  | todo | |
| CSP-053 | 754 | Settings | Layout settings and modules | core |  | todo | |
| CSP-054 | 755 | Settings | Legal notices | rust-system | admin/health (legal) | todo | |
| CSP-055 | 759 | Settings | Live TV settings: channel sets, channels per page, Look (theme, preview, logos), | module: WittyTV |  | todo | |
| CSP-056 | 760 | Settings | Logs and diagnoser pages on the server | rust-system | admin/logs, admin/health | done | crates/wms-http/tests/admin_screens.rs: every_page_renders_for_an_administrator_and_passes_the_page_checker, tabs_say_which_is_open_and_draw_only_it, the_log_bundle_is_a_download |
| CSP-057 | 765 | Settings | Notices | rust-system | admin/health (notices) | todo | |
| CSP-058 | 766 | Settings | Notification choices | rust-system | you/notifications, admin/notifications | todo | |
| CSP-059 | 767 | Settings | Notifications: choose kinds | rust-system | you/notifications, admin/notifications | todo | |
| CSP-060 | 768 | Settings | Personal colour picker on phone, tablet and Mac: system colour picker per colour | core |  | todo | |
| CSP-061 | 773 | Settings | Recording options (keep, start early, end late) | module: WittyTV |  | todo | |
| CSP-062 | 781 | Settings | Server settings on the server's website | core |  | todo | |
| CSP-063 | 789 | Settings | Show or hide settings TV-only rows | SDUI SDK (witty-screens) |  | todo | |
| CSP-064 | 790 | Settings | Signed-in devices | rust-system | you/devices | todo | |
| CSP-065 | 798 | Settings | Version tag | core |  | todo | |
| CSP-066 | 801 | Settings | Your colours (personal theme colours): change any theme colour just for you, gro | core |  | todo | |
| CSP-067 | 830 | Notifications | Bell list | rust-system | you/notifications, admin/notifications | todo | |
| CSP-068 | 831 | Notifications | Choose what you are told about | rust-system | you/notifications, admin/notifications | todo | |
| CSP-069 | 832 | Notifications | Clear one notification | rust-system | you/notifications, admin/notifications | todo | |
| CSP-070 | 834 | Notifications | Mark notifications read | rust-system | you/notifications, admin/notifications | todo | |
| CSP-071 | 837 | Notifications | Notifications list | rust-system | you/notifications, admin/notifications | todo | |
| CSP-072 | 838 | Notifications | Notifications page | rust-system | you/notifications, admin/notifications | todo | |
| CSP-073 | 839 | Notifications | Notifications tab | rust-system | you/notifications, admin/notifications | todo | |
| CSP-074 | 899 | Away from home | Code for a TV away from home | rust-system | admin/connect, you/devices | todo | |
| CSP-075 | 907 | Away from home | Invite a device | rust-system | admin/connect, you/devices | todo | |
| CSP-076 | 914 | Away from home | Remote access devices list | rust-system | admin/connect, you/devices | todo | |
| CSP-077 | 915 | Away from home | Remove a device from away access | rust-system | admin/connect, you/devices | todo | |
| CSP-078 | 75 | Sign-in | Get a TV sign-in invite from a phone | rust-system | admin/connect, you/devices | todo | |
| CSP-079 | 936 | Diagnostics | Section failed with Retry | SDUI SDK (witty-screens) |  | todo | |
| CSP-080 | 22 | Connect | Create an invite link for another device | rust-system | admin/connect, you/devices | todo | |
| CSP-081 | 829 | Accessibility | Touch-sized targets | SDUI SDK (witty-screens) |  | todo | |
| CSP-082 | 865 | System integration | Logo for light or dark look | core |  | todo | |
| CSP-083 | 941 | Other | Activity button showing the server's background work (scans and other jobs) with | core |  | todo | |
| CSP-084 | 942 | Other | Activity settings shortcut for administrators (opens the server's activity page) | core |  | todo | |
| CSP-085 | 943 | Other | Activity sheet with "Now" and "History" tabs | core |  | todo | |
| CSP-086 | 945 | Other | Alert and notice close action | SDUI SDK (witty-screens) |  | todo | |
| CSP-087 | 948 | Other | Apple TV screens without a web view | SDUI SDK (witty-screens) |  | todo | |
| CSP-088 | 955 | Other | Footer with server version number and stage tag (e.g. pre-release badge) and leg | core |  | todo | |
| CSP-089 | 966 | Other | Pause, Resume and Cancel buttons on a running task | core |  | todo | |
| CSP-090 | 970 | Other | Record a programme: start early and finish late (On time, or padding minutes); r | module: WittyTV |  | todo | |
| CSP-091 | 980 | Other | Settings and You are one menu entry at the end; hidden entries follow the househ | core |  | todo | |
| CSP-092 | 984 | Other | Try again and "Scan again" on failed history items, with the error and suggested | core |  | todo | |
