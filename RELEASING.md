# Making a release

1. Try the app by hand on Windows and on Ubuntu, with the list below.
2. In a pull request, set `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and describe the changes in `CHANGELOG.md` under a heading such as `## 0.1.0`. `scripts/release-notes.sh v0.1.0` prints the text of the release.
3. Once that is merged, name the version:

   ```sh
   git switch main && git pull
   git tag v0.1.0 && git push origin v0.1.0
   ```

   GitHub checks and builds everything again. After about 15 minutes there is a **draft** with the `.exe`, the `.deb` and their checksums on the Releases page. Nobody else can see it.
4. Download both files from the draft and open the app from each of them.
5. Publish the draft. From then on, everybody with an older version sees a notice in the app. It goes by the release that GitHub calls "Latest", so a pre-release tells nobody.

If something is wrong with the draft, delete it and its tag (`git push --delete origin v0.1.0 && git tag -d v0.1.0`), fix the problem and start again at step 2. Never change a release that is published. Make a new version instead.

## Try by hand

On both systems:

- [ ] The window opens, all of it can be seen, down to the bar at the bottom, and the numbers change every second.
- [ ] **Processes:** sort by memory, search, open the properties of a program, and end one that you started yourself.
- [ ] Ask to end a process that is not yours. The system wants an administrator to agree. Choose **Cancel**.
- [ ] Scroll a long list with the wheel and with a touchpad, also past its end.
- [ ] Go to another window with Alt+Tab and come back, without touching the mouse. The wheel and a click work at once.
- [ ] **Performance:** open every item, look at 24 hours, point at a spike, export a file.
- [ ] **Startup** and **Services:** switch something harmless off and on again.
- [ ] **Settings:** the light theme, a size of 150%, and the licences. "Tell me about new versions" does not say that GitHub could not be asked. (It does as long as no release is published.)
- [ ] Turn on the tray and close the window. The icon brings it back.
- [ ] Open Task Winlu a second time, with the window open and with the window hidden. It comes to the front, and there is still one icon.
- [ ] Press the shortcut (Ubuntu: Ctrl+Shift+Esc, Windows: Win+Shift+Esc after turning it on in the settings) with Task Winlu closed, open and behind another window. Turn it off, and nothing opens any more.
- [ ] Sign out and in again. The shortcut still works. The charts still show the time before.
- [ ] Turn off animations in the settings of the system. Nothing slides any more.

On Ubuntu also: install the package, open Task Winlu from the app menu, and remove the package again.
