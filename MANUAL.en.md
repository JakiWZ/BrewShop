# BrewShop: user manual

A guide for first-time users. You do not need to know Homebrew or the Terminal. Versione italiana: [MANUALE.md](MANUALE.md).

## 1. What BrewShop is

BrewShop is a Mac app that installs, updates and removes programs through [Homebrew](https://brew.sh), without typing commands. It works like a small app store.

Homebrew has two kinds of packages:

- **Apps (casks)**: programs with a window, like Firefox or Visual Studio Code. They are the only ones shown at first.
- **Tools (formulae)**: Terminal programs, like `wget`. Turn them on in Settings (see 5).

## 2. Before you start

- You need a Mac with [Homebrew](https://brew.sh) already installed.
- Install: download the DMG from the releases page and drag BrewShop to Applications, or run `./install.sh` in the project folder. The first time you open the app from the DMG, macOS warns that it is not verified: open it with right-click > Open.
- On the first launch you see "Loading the catalog…": BrewShop downloads the list of packages. On later launches it shows the saved list at once and refreshes it in the background.
- The language (Italian or English) follows your Mac and can be changed in Settings.

## 3. The window

- **Top bar**
  - **Discover**: apps as cards, the most installed of the last 30 days first (favourites on top), with a filter per category. Each card has **Install**, or **Open** for an installed app. On top: available updates and installed apps to check.
  - **My apps**: what is already on your Mac, by category; the *To check* group (unsafe, third-party or no longer found) comes first. It opens on *Installed by you* (apps, the tools you asked for and anything to check); *All* adds the programs installed only as support for others.
  - **Updates**: what has a new version. The number next to it says how many.
  - **Services**: programs that run in the background (only with tools turned on, or if some exist).
  - On the right: **Guide**, **Log**, **Settings** and the dot that says whether the catalog is up to date.
- **Search**: filters the current section by name or description. The most relevant results (exact name, then names starting with what you typed) come first.
- **Categories**: Homebrew has none, BrewShop guesses them from the words of the description: an app may end up in the wrong one or in *Other*. Each category shows six cards; **See all** opens the whole list.
- **Cards**: name, description and labels: *Unsafe* (red), *Third-party* (orange: it only comes from an outside tap, with no other known problem), *Installed* (green), *Update available* (orange), *Pinned* and *Tool* (grey).
- **Details**: click a card to open the package page with description, version, website, dependencies, notes from Homebrew and buttons. *Back* or Esc returns to the list.
- **Activity (bottom)**: shows live what Homebrew is doing. It opens by itself when an operation starts and has a **Cancel** button.

The window size and position are remembered.

## 4. What you can do

### Find and install an app
1. In **Discover** type the name in the search field.
2. Click the right card.
3. Press **Install** and wait: progress is in the *Activity* drawer.

Some apps ask for your Mac password: see 8. A *Deprecated* package can still be installed but Homebrew plans to remove it; a *Disabled* one cannot be installed.

### Update
- **One app**: in **Updates** press **Update** on its row.
- **A few**: tick the boxes on the left of the rows and press **Update selected (N)**.
- **Everything**: press **Update all (N)** at the top right.
- **Ignore a version**: from the row's "…" menu choose *Ignore this version*. The package leaves the updates and the notifications until a newer version is out; you find it in the *Ignored* row and one click restores it. "Update all" does not touch ignored packages.
- **Reload** downloads the catalog again and checks for news. Use it if a version that just came out is not listed.
- You rarely need it: at launch, when you return to the window (at most every 10 minutes) and periodically BrewShop silently refreshes Homebrew's index and the installed packages, including changes made in Terminal.
- Apps that update themselves (Chrome, Claude…) are listed only if you turn that on in Settings. They carry the note *updates itself* and a **Reinstall** button; "Update all" asks for confirmation because they may quit.
- Homebrew sometimes offers to update an app to the very version you already have (it happens with apps like DataGrip, whose own version is written in a different format). BrewShop doesn't list it: there would be nothing to install.
- *app not found* instead of the button: the app is no longer in Applications (deleted or moved by hand) and Homebrew cannot update it. If you deleted it, open the details and use **Uninstall**.
- Pinned tools (see below) are not listed among the updates.
- After updating a tool that runs as a service, BrewShop offers to restart it: until you do, the old version keeps running.

### Cancel an operation
In the *Activity* drawer press **Cancel**: the Homebrew command is stopped. An install stopped halfway may have to be run again. If you close the window during an operation, BrewShop asks first.

### Reinstall
In the details of an installed package, "…" menu > **Reinstall**: downloads and installs the current version again.

### Uninstall
1. Open the app's details.
2. In the **Danger zone** press **Uninstall**. A second click on *Sure? Click again* is needed.
3. **Uninstall and move data to the Trash** also removes the app's settings and files. They go to the Trash (a few apps delete them outright): the space comes back when you empty it.
4. For a tool every installed version is removed, even if it is pinned.
5. If the tool has a running service, it is stopped first (for a system service macOS asks for the password). A service started as root leaves the tool's folder to root: BrewShop gives it back to your user (again with the password) and finishes the uninstall.

### Favourites
The star at the right of each row adds the app to your favourites or removes it. Favourite names are coloured.

### Pin (tools only)
In the details, **Pin (block updates)** in the **…** menu keeps a program at its version. **Unpin updates** undoes it.

### Services
In **Services** pick a service and use **Start**, **Stop** or **Restart**. They take effect at once. System services (root) ask for the administrator password.

## 5. Settings

**Appearance**
- *Also show command-line tools*
- *Also show apps that update themselves*
- **Language**: Italiano or English.
- **Theme**: System, Light, Dark.
- **List density**: Normal or Compact.
- *Show descriptions* and *Show app icons* (downloads icons from websites through a Google service, which sees the site names).

**Notifications**
- *Background check*: when on, BrewShop checks for updates even while the app is closed, every 15 minutes or every 1, 6 or 24 hours.

**Maintenance** (each entry says whether it reads or changes)
- **Check (brew doctor)**: looks for problems in Homebrew. It changes nothing.
- **Clean up (brew cleanup)**: deletes old versions and caches. Warning: it frees space but cannot be undone. BrewShop never runs it by itself.
- **Remove unused dependencies (brew autoremove)**: uninstalls tools left only as a dependency of packages already removed. Uninstalling a package does not remove them by itself.
- **Export a Brewfile to the Desktop**: saves the list of your packages to a `Brewfile`. An existing one is not overwritten.
- **Install from the Brewfile on the Desktop**: installs everything the `Brewfile` lists, for example one exported from another Mac.

**Tap**: third-party package repositories. Add one by typing `user/repo` and remove it with two clicks.

**About**: version and where BrewShop keeps its files.

## 6. Keyboard shortcuts

| Keys | Action |
|------|--------|
| Cmd+F | Go to the search field |
| Cmd+1 ... Cmd+7 | Discover, My apps, Updates, Services, Settings, Log, Guide |
| Up / Down arrow | Move the selection |
| Esc | Clear the search or go back |

No shortcut installs, updates or removes anything: that always takes a click.

## 7. Background notifications

With the background check on, BrewShop checks for updates even while the app is closed and shows a notification when a new package is outdated (those already announced are not repeated). Turn it on and off in *Settings > Notifications*; it does not turn on while BrewShop runs straight from the DMG: move it to Applications first. If you get no notifications: *System Settings > Notifications > BrewShop*.

## 8. Administrator password

Some apps (drivers, extensions…) and system services need administrator rights. BrewShop shows the macOS dialog for the password. If you do not enter it, the operation does not start.

## 9. Common problems

| Problem | What to do |
|---------|------------|
| Greyed-out buttons (offline) | The catalog cannot be reached. They come back by themselves; if the rest of the network works press **Work anyway** in the warning. |
| "Catalog not refreshed" / "unavailable" | The last download failed; the previous copy is used. Press **Retry**. |
| "Homebrew cannot be read" | Homebrew does not answer. BrewShop keeps the last good list; hover over the warning and look at **Log**. |
| An operation never ends | Press **Cancel** in the Activity drawer. |
| "Full Disk Access" error while uninstalling an app | Enable BrewShop in *System Settings > Privacy & Security > Full Disk Access* and restart it. |
| `Cannot resume` error on a download | BrewShop retries once by itself. If it persists, try again later. |
| Error 429 or 502 | The vendor's site is overloaded: try again later. |
| A new version is not listed | Press **Reload**. |

## 10. Glossary

- **Cask**: an app with a graphical interface.
- **Formula**: a Terminal program.
- **Pin**: keeps a package from being updated.
- **Zap**: uninstall that also moves the app's data to the Trash.
- **Brewfile**: a text file listing packages, useful to redo the installation on another Mac.
- **Service**: a program that stays active in the background.
- **Tap**: a third-party package repository added to Homebrew.
