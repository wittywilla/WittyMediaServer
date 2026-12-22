# Background tasks

See what your server is busy with, how far along it is and what went wrong, from the activity button in the top bar. Library scans, backups, conversions and other long jobs all show here.

- [The activity button](#the-activity-button)
- [Who sees it](#who-sees-it)
- [What's going on now](#whats-going-on-now)
- [Pausing and cancelling](#pausing-and-cancelling)
- [History](#history)
- [What doesn't show here](#what-doesnt-show-here)

## The activity button

The button is in the top bar, just left of the account menu. On a phone it sits at the right of the row of sections.

![The activity panel open, showing what the server is doing](images/activity.webp)
*The activity panel. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

- While something is running, a ring around it shows how far along everything is, with a count.
- A **!** means something finished with a problem you haven't looked at.
- When nothing is going on, it's quiet.

Press it to open the **Activity** panel, which has two tabs: **Now** and **History**.

## Who sees it

Open **Settings → Activity**.

**On this account**, anyone who's offered the button can turn off **Show the activity button**. That only changes what you see, and the work carries on either way.

**On this server**, administrators choose for everyone:

| Setting | What it does | Default |
|---|---|---|
| **Activity button** | Off hides it from everyone, administrators too. Background work carries on, and is still in the log | On |
| **Who else can see it** | **Only administrators**, **Adult profiles too**, or **Everyone, including kids and guests** | Only administrators |

Press **Save** to apply them.

Anyone who isn't an administrator gets a read-only view, and sees less:

| | Administrator | Anyone else allowed |
|---|---|---|
| **Which tasks** | All | Those on libraries they can see, their own, and general ones. Never backups, repairs, module work or other admin-only work |
| **File names and paths** | Yes | No |
| **Who started it** | Yes | Only if it was them |
| **The words of an error** | Yes | No, because these often hold paths. They get a general sentence, and how many problems there were |
| **Pause, Resume, Cancel, Try again, clearing the history** | Yes | No |

## What's going on now

The **Now** tab groups work by library, with the server's own work after that, under **This server**. Each task shows:

- what it is, who started it and when;
- how far along it is, its speed and about how long is left, when that's known;
- which stage it's at, and what it's working on now. A library scan lists its stages under one bar that runs from start to end, with those done ticked, rather than a bar that starts again at each;
- how many problems it has met. Open that to read them. The first 50 are kept here, and **Settings → WittyLog** has the rest.

If the panel says **Reconnecting to the server**, what you're looking at may be out of date.

## Pausing and cancelling

Only tasks that can stop safely offer these buttons, so not every task has both.

- **Pause** and **Resume** are offered on library scans, finding suggested matches, finding out about games, and library transcoding.
- **Cancel** is offered on library scans, backups and restores, repairs, WittyDiagnoser checks, finding suggested matches, streaming listings, library transcoding, and finding channels on a tuner.

Both take effect when the job next reaches a point where it can stop, which is usually within a moment. A task says **Pausing…** until then. A scan stops at the next file, even while it's still walking through the folders.

A cancelled scan can be run again, and picks up where it stopped: files it has already seen, unchanged, take almost no time.

Modules' own tasks show here too, but they don't offer **Pause** or **Cancel**.

## History

The **History** tab lists what has finished, newest first, with how long it took and what came of it. **All** and **Failed** choose what's listed, and **Show more** goes further back.

- Anything that failed says what happened and what to do. **Technical details** has the error as it came.
- **Try again**, or **Scan again** on a scan, starts it again, where that's possible.
- The bin button removes one task from the list, and **Clear history** removes them all. **Settings → WittyLog** keeps its own record either way.
- Work that was running when the server stopped shows as failed, saying so. A library scan cut short this way carries on at the next start, and administrators get no failed-scan [notification](NOTIFICATIONS.md) for it.

Under **Settings → Activity**, **Keep at most** (10 to 5,000 tasks, 500 by default) and **For no longer than** (1 to 365 days, 30 by default) limit how much is kept. When either limit is reached, the oldest goes first.

## What doesn't show here

- Thumbnails and intro detection have no tasks of their own yet.
- A game scan's bar starts again between its stages, because each stage counts on its own.
- Some small jobs that wake up and find nothing to do leave no trace.

---

<sub>WittyMediaServer documentation</sub>
