# Changelog

What changes for the people who use Task Winlu. Versions follow [Semantic Versioning](https://semver.org).

## 0.6.2

- **Updates work again on Windows when one of GitHub's servers is out of reach.** The download stopped with "the server did not answer in time", each time again, although the internet was fine. It now takes the server that answers first. To get here from 0.6.0 or 0.6.1, you may have to download it once more by hand.

## 0.6.1

- **The GPU page shows much more.** On Windows: graphs for 3D, copy, video encode, video decode and shared memory, the driver with its date, where the card is plugged in, its DirectX level and the memory it keeps for itself. On Ubuntu, NVIDIA cards show video encode and decode.
- **The temperature of each core on Windows**, under **Performance → CPU → Per core**, while MSI Afterburner is open and watches them.
- **No gaps in the graphs on Windows** when the driver takes long to tell the temperature of the processor.

## 0.6.0

- **Updates on a slow connection.** On Windows, the download gave up after a few seconds with "OS Error 12002". It now waits longer, tries three times, and says in plain words what is wrong.
- **The CPU temperature on Windows**, on laptops with Intel's thermal driver. Windows wants an administrator to allow it once. The switch is in the settings.

## 0.5.0

- **More in Details:** the CPU affinity of each process, what it reads and writes per second and how often, and on Windows its handles, its commit size and the name of its priority.
- **Your own columns in Details.** Right-click the title of a column to move or hide it, or pick from all of them under **… → Choose columns**.
- **The search understands numbers**, such as `cpu>5` or `mem>500`, and `user:` and `status:`.
- **Right-click a program** to go to its line in Details and, on Windows, to switch to its window.
- **Properties** list the threads and, on Windows, the account with its domain, administrator rights, and whether the program is a 32-bit one.
- **Sort by** is also in the menu **…**, and rows that open fade in.

## 0.4.0

- **Updates inside the app.** **Download** gets the new version, and **Install and restart** puts it in the place of the old one. No more second copy among your downloads. It works from this version on: to get here from an older one, download it once more by hand.

## 0.3.0

- **The temperature of each core.** On Ubuntu with an Intel processor, **Performance → CPU → Per core** shows it next to the load. Windows and most AMD processors do not report it.
- **Cards.** Graphs, cores and numbers lie on cards with a soft shadow, in one grid that follows the size of the window. In numbers such as "8.5 / 14.8 GB", the one that matters is large.
- **Short peaks stay visible** in the small graphs over a long time, as a pale area behind the line.
- **Startup apps have readable names on Ubuntu**, and the icon that belongs to them.
- **Details** cuts off less: the start is short, such as "14:05:31" or "31 Dec, 21:40", and the whole date is one hover away.
- **Notes at the pointer** show what is cut off, once. They no longer repeat what can be read anyway, or stay open on top of the properties.
- **Opening Task Winlu just while it closes** works. Before, the next start could open a second window.

## 0.2.0

- **Open it with a shortcut.** On Ubuntu, **Ctrl+Shift+Esc** opens Task Winlu, as soon as you have opened the installed app once. If the keys already have another use, that stays as it is. On Windows they belong to its own task manager, so it is **Win+Shift+Esc** there, once you turn it on. The switch is in the settings.
- **A new look.** The pages stand on the left with icons, and what can be done with the selected program stands above the list. The names of the pages fold away in a narrow window.
- **One calm colour** for the load of programs and for the graphs: the accent of your desktop, or one that you choose.
- **The columns fit into the window.** In a narrow one, the less important ones step aside. Each keeps to one unit, so the rows can be compared at a glance.
- **Performance** shows the most important numbers large, under the graph.
- **On Windows, background processes have readable names** instead of the names of their files.
- **On Ubuntu, opening Task Winlu again brings it to the front** when it is behind other windows. Before, there was only a notice.

## 0.1.0

The first release.

- **Processes** with their CPU, memory, disk, network and GPU use, as apps, as a tree or as a plain list. End, suspend, priority, CPU affinity and properties.
- **Performance** charts of CPU, memory, disks, network and GPU, from the last minute to the last 24 hours. Point at a spike to see which programs caused it.
- **Startup apps, services and users.**
- **24 hours of history** that survives a restart. In the tray, Task Winlu keeps recording without a window.
- **Administrator rights for one action at a time**, never for the whole app.
- **A notice when there is a newer version.** It asks GitHub once a day, downloads nothing by itself, and can be turned off.

What it cannot do yet is under [Limits](https://github.com/codewithowais7/task-winlu#limits).
