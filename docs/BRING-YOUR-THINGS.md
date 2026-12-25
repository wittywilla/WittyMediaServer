# Bringing your things over from another media server

Coming from another media server, you don't have to start again. You can bring what people watched, where they stopped, their ratings, and their lists and collections.

You choose a file, see what is in it, and decide. Nothing changes until you press **Bring these over**, and you can undo it afterwards.

- [Before you start](#before-you-start)
- [Step by step](#step-by-step)
- [What comes over, and what doesn't](#what-comes-over-and-what-doesnt)
- [What happens to things that are here already](#what-happens-to-things-that-are-here-already)
- [Undoing it](#undoing-it)
- [Making a list yourself](#making-a-list-yourself)
- [Your privacy](#your-privacy)
- [When something goes wrong](#when-something-goes-wrong)
- [Files in your media folders](#files-in-your-media-folders)

## Before you start

- **Add your libraries first, and let the scan finish.** What comes over is looked up among the titles here. A title that hasn't been found yet can't get anything.
- You need to be an **administrator**. The server asks for your password once more before it changes anything.
- Your old server is only read from a copy. It stays as it is, and you can keep using it.

## Step by step

1. Open **Settings → Bring your things over**. During first-time setup it is the step after **Media**.
2. Choose **where you're coming from**. The page then says which file to copy and where it is.
3. **Stop the other server**, copy the file, and start it again if you like. A copy made while it runs can be damaged or miss the newest things.
4. Choose the copy. You can choose a whole folder too: only the files that are needed are sent.
5. Look at **what is in the file**: how much each person has, which titles are here, and which aren't.
6. Under **Whose is whose?**, choose the account here for each person. You can also have a **new account** made, or leave somebody behind. A new account gets a password from you.
7. Untick what you don't want, and press **Bring these over**.

### The files it reads

| Kind | What you choose |
|---|---|
| A server's database | The copy of its database file. The page names it. Some servers keep people's names in a second file: choose both at once |
| A player's database | The copy of its video database. It belongs to one person, whom you choose |
| A list | A CSV or JSON file, up to 32 MB: an export from another server or a website, or [one you made](#making-a-list-yourself) |
| `.nfo` files | The folder with your media, for programs that write what you watched into the `.nfo` files beside it. Collections in them come too |

A database can be up to 2 GB.

## What comes over, and what doesn't

| | |
|---|---|
| **What was watched** | Watched or not, how many times, and the days, as far as the file says |
| **Where people stopped** | The place in each title that wasn't finished |
| **Ratings** | This server has likes and dislikes, not stars. A rating of 7 or more out of 10 becomes a like, and 4 or less a dislike. What lies between stays behind, and the page says how many. Favorites become likes |
| **Lists** | A person's own lists go to their account. Collections that belong to everybody become shared collections of yours |
| **People** | Their names, to choose accounts for. Never their passwords |

Left behind: passwords, posters and descriptions, settings, automatic playlists (they have a rule, not titles), playlists that don't say whose they are, and titles that aren't in your libraries.

**How titles are found.** First by their numbers at TMDB, IMDb, TheTVDB, TVmaze and AniList. Then by name and year, or show, season and episode. Then by the name of the file and its folder. A title that could be more than one here is left out rather than guessed.

## What happens to things that are here already

What is here always wins when it is newer:

- What is watched here **stays watched**.
- The place in a title changes only when the other server's is **later** than the one here. Something without a date counts as older.
- The number of times watched becomes the **larger** of the two. They aren't added up.
- A like or dislike given here **stays**.
- A list with the same name gets the titles that aren't in it yet.

Bringing the same file over again adds nothing twice.

## Undoing it

Under **Brought over before**, press **Undo** beside it. Everything that was added goes away, and everything that was changed goes back to what it was.

What people did since then stays. Somebody who watched on after you brought things over keeps their newer place. Lists that were made go too, unless somebody renamed them or put something in. An account that was made goes too, unless somebody is signed in with it or it has something of its own. The page says how many things stayed.

## Making a list yourself

Any spreadsheet program can save a CSV file. The first line names the columns, in any order, and capitals don't matter. Commas, semicolons and tabs all work. Only the title is needed.

| Column | What to write |
|---|---|
| `Title` | The name of the movie or episode |
| `Year` | The year it came out |
| `Type` | `movie`, `episode`, `show`, `song`, `video` or `book`. Without it, a line with a show is an episode, and any other a movie |
| `Show`, `Season`, `Episode` | For an episode: the show's name and the two numbers |
| `Artist`, `Album` | For a song |
| `IMDb`, `TMDB`, `TVDB` | The title's own number there: the surest way to find it |
| `Watched` | `yes` or `no` |
| `Watched at` | When, such as `2024-01-05` or `2024-01-05 20:30`. A line with only a date counts as watched |
| `Plays` | How many times |
| `Position` | Where you stopped, in seconds or as `1:23:45` |
| `Rating` | Out of 10. If no rating in the file is above 5, they count as out of 5 |
| `Liked`, `Watchlist` | `yes` puts a like on it, or puts it in Watch later |
| `User` | Whose line it is, when there are several people |
| `List` | A list to put it in. Several are kept apart with `\|` |

```csv
Title,Year,Show,Season,Episode,Watched at,Rating,List
Paper Boats,2020,,,,2024-01-05,8,Rainy days
First Light,,Moon Garden,1,2,2024-01-06,,
```

A JSON file holds a list of the same things: `[{"title": "Paper Boats", "year": 2020, "watched": true}]`. The file from **Your account**, with one person's history from another server like this one, works too.

## Your privacy

- The server reads only the parts of the file it needs. **Passwords, sign-in keys and addresses are never read**, and the database itself is opened so that it refuses to give them out.
- The file is deleted from the server as soon as it has been read. What was read is kept in memory for up to 12 hours, only for the administrator who sent it. **Choose another file** forgets it at once.
- Nothing in the file is run, and no path in it is opened. Paths are only compared, to recognize a title by its file.
- Nothing is sent to the internet.
- The page shows which titles are here and which aren't, but not who watched which.

## When something goes wrong

| The page says | What to do |
|---|---|
| This isn't a file the server knows | Check the steps for where you're coming from. The name of the file is in them |
| The file is damaged or was copied while the other server was running | Stop the other server, copy the file again, and choose the new copy |
| The other server was still running | The same. A file ending in `-wal` beside the database holds the newest things until the server is stopped |
| This file only holds the names of the people | Choose the other database from the same folder as well |
| There is more in this file than the server takes at once | Split a list into smaller ones, and bring them over one after the other |
| Many titles aren't here | Wait until your libraries are scanned, and press **Check again**. [Fix wrong matches](FIXING-METADATA.md) first if there are any |

## Files in your media folders

This server can write pictures and `.nfo` files into your media folders. Before the first scan it asks whether it may. If another program already keeps files like these there, **Don't write there** is the answer it leads with, because another server that still uses the folders would read them too. Files that are there already are kept either way.

- The answer holds for the whole server. Change it under **Settings → Metadata and artwork**.
- When you add folders later that hold another program's files, it asks again, for those folders only. If you say no, the library is made read-only: nothing at all is saved in its folders. The switch is under **Settings → Libraries**, beside the library, under **More**.
- An app that adds a library without asking changes nothing for you: where another program's files are found and nobody has chosen yet, nothing is written.

---

<sub>WittyMediaServer documentation</sub>
