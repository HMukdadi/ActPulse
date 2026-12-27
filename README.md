# ActPulse

A Windows tray app that watches your GitHub Actions. It tells you when a run fails and lets you
re-run it without opening the browser.

**[Download for Windows](https://github.com/HMukdadi/ActPulse/releases/latest)**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/activity-dark.png">
  <img src="assets/screenshots/activity-light.png" alt="The ActPulse window: one failed run with a Re-run button, two runs in progress with a bell, and recent runs" width="860">
</picture>

## What it does

- **Notifications** when a run fails, passes again, or takes much longer than usual.
- **A bell** on any running workflow, to be told when that run ends.
- **Re-run, cancel or start** workflows from the app.
- **Copy the error**, ready to paste into an AI coding assistant, or search and save the full log.
- **Did not start**: says when GitHub refused a run, for example because the spending limit is reached.
- **Pull requests** in one list, with their checks and reviews, and a notification when one can be merged.
- **Merge** a ready pull request from its row, after a question and a fresh check, or agree while its
  checks run and have it merged when they pass.
- **Insights**: this month's Actions usage and what it is heading for, what each workflow costs,
  self-hosted runners, and how often each workflow fails.
- **Several GitHub accounts** at once, mute and quiet hours, light and dark mode.

## Screenshots

The projects and people shown are made up.

**Pull requests**, with their checks and reviews:

<img src="assets/screenshots/pull-requests.png" alt="Three pull requests: one approved, one with failed checks, one draft" width="720">

**Insights**: usage, runners and trends:

<img src="assets/screenshots/insights.png" alt="Usage of $5.64 of $12 this month, one self-hosted runner, and failure rates of two workflows" width="720">

**The small window** by the clock:

<img src="assets/screenshots/tray.png" alt="The tray window: one failed run and two in progress" width="380">

## Install

Download the newest installer from
[Releases](https://github.com/HMukdadi/ActPulse/releases/latest) and run it. It is
not code-signed, so Windows may show "Windows protected your PC". If you trust it, choose
**More info**, then **Run anyway**.

## Update

**Settings → About → Check for updates**. If there is a newer version, **Update and restart**
installs it, and what it changes is listed first. Nothing is checked until you press the button. After
an update, the main window shows once what is new.

## Sign in

You can watch several GitHub logins at once. Add or remove them under **Settings → GitHub accounts**.
Repositories from all of them appear in one list. If one login expires, the others keep being
watched. Upgrading from 0.2.0 keeps your login and chosen repositories.

- If the GitHub command line (`gh`) is signed in on this PC, press **Use <your login>**.
- Otherwise paste a fine-grained token with the repository permissions **Actions: Read and write**
  and **Metadata: Read**. Add **Contents: Read** if you want to run workflows by hand, and
  **Pull requests: Read-only** to list pull requests and be told when one can be merged. To merge
  from ActPulse, both need **Read and write**.
- For **Insights**, add the repository permission **Administration: Read-only** (runners) and the
  account permission **Plan: Read-only** (minutes). With `gh`, minutes need
  `gh auth refresh -h github.com -s user`, which also lets that sign-in change your profile.

Then choose the repositories to watch.

## What it reads and stores

- It talks only to GitHub: your repository list, their workflow runs and jobs, and job logs when
  you ask for them. To run a workflow by hand it also reads the workflow files, branches and
  environments. It reads open pull requests, their reviews and whether they can be merged every
  2 minutes, also while the window is closed. It sends only re-run, cancel, run and
  merge requests that you asked for. **Save** writes a log to your Downloads folder.
- A pasted token is kept in Windows Credential Manager. A `gh` login is read when needed and is
  never saved by this app.
- Settings (watched repositories, mutes, quiet hours, what was already notified, unused
  re-run button codes, runs with a bell, pull requests told of as ready, pull requests to merge when
  ready, merges being followed, notifications held back, the version whose news you saw) are a JSON file in
  `%APPDATA%\com.actionsmonitor.app\`. It contains no token.
  `costs.json` beside it keeps the minutes of this month's runs, so that they are read once.
- **Copy** puts log text on your clipboard. GitHub hides saved secrets in logs, but check for
  private names or data before pasting it elsewhere.

## Using it

The side bar has **Needs you**, **All activity** and **Running now**, then your repositories and
**Add repositories**. **Pull requests** lists the open ones with their checks (GitHub Actions only)
and review state. One that can be merged now says **Ready to merge**, and you are told once for each
new commit: its checks passed, it has no conflicts, it is no draft and nobody asked for changes. A
pull request without any workflow run is not told of.

ActPulse merges only what you confirmed. After **Merge** it asks GitHub again first, and merges
nothing if the checks no longer pass, a commit was added, or the target branch changed. It merges in
a way the repository allows: as one commit if it can, else with a merge commit, else by rebasing. A
merge can start a deployment.

While the checks run, **Merge when ready** agrees to a merge beforehand. ActPulse then looks every 2
minutes and merges once every check has passed, after the same look at GitHub. It stops, and tells you
why, when a check fails, a commit is added, the target branch changes, someone asks for changes, there
is a conflict, or 2 hours have passed. **Cancel** takes it back. ActPulse has to be running; its window
may be closed. During quiet hours or a pause it still merges, and tells you afterwards.

After a merge made here, one notification says when everything it started has ended, and what passed or
failed. It is about the workflows: a passed deployment workflow may have decided not to deploy.

At the foot of the side bar, **Pause notifications** silences them for an hour or until 8:00 in the
morning; failures still appear in the app.

Click a notification to open the run it is about, or **Insights** for runners and the allowance. This
also works later from the Windows notification list (`Win+N`), and it starts ActPulse if it was
closed. The installer registers `actpulse://` links for this. Any program or web page can open such
a link, but only the **Re-run failed jobs** button of a notification can start a re-run, and it
works once.

Security software can refuse to register these links. Notifications can then be clicked only while
they are on screen and ActPulse is running. **Settings → About** says so when that is the case.

The bell on a running workflow gives you one notification when that run ends, whatever the result,
also for a muted repository. It waits while notifications are paused. A run that takes at least twice
its usual time, and at least 10 minutes more, is reported once and marked **longer than usual**. With
fewer than three passed runs to compare, that is after an hour. ActPulse never cancels a run by itself.

**Did not start** marks a run that GitHub refused, for example because the spending limit is reached.
There is no log then. The reason is shown when GitHub gives it to your sign-in. One cause gives one
notification, until a workflow it stopped passes again. Trends still count these runs as failures.

**Insights** also says what the month is heading for: what is spent, plus the average of the last 7
days for each day left. You are told once a month if that reaches your allowance. It is an estimate:
it starts on the 5th, GitHub's figures can lag, and a busy week can give a warning that turns out
not to be needed.

**Cost by workflow, this month** is worked out from how long each job ran, every started minute
counted, at the price GitHub billed the repository per minute. GitHub itself bills only per
repository, so small differences are normal. Without access to billing, or for somebody else's
repository, it shows minutes only. **Same code tested again** counts runs for a push or a pull
request whose workflow had already passed on the same files.

**Insights** keeps its last figures while GitHub cannot be reached, and says when they are from.

The number on the tray icon is how many runs need you. Closing the window keeps the app running;
quit from the tray menu. In the list: up and down move, `R` re-runs the failed jobs, `L` opens the
log, `/` finds a repository, `Esc` goes back.

## Development

ActPulse is built with [Tauri 2](https://tauri.app), Rust, React and TypeScript, and runs on Windows
only. Install [Tauri's prerequisites](https://tauri.app/start/prerequisites/) first.

```powershell
npm install
```

Start the app:

```powershell
npm run tauri dev
```

Run the tests:

```powershell
npm test
```

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
```

## Licence

Copyright (C) 2026 HMukdadi. ActPulse is free software under the [GNU AGPL, version 3](LICENSE).
