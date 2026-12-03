# VIctory xmem desktop app

GTK4/libadwaita front-end for the existing project scripts. It does not replace
or reimplement `run.sh`, `setup.sh`, or `build.sh`.

## Features

- Start the game (`./run.sh play`), run a verbose debug play (`VICTORY_UM_LOG=2`), prepare shaders, warm pipelines, and run
  the full system doctor.
- Run project setup/repair and build the diagnostics profile.
- Select the project folder, game dump folder, and optional Proton folder.
- Edit the supported settings in the project's `run.conf`:
  `GAME`, `PROTON`, `VICTORY_UM_LOG`, and `VICTORY_UM_SUBMIT_LOG`.
- Stream task output into the GUI and cancel a running task.
- English is the default UI language; German is selected automatically for a
  German desktop locale. The language can be selected in Settings (restart
  required). German deliberately translates “Warm pipelines” as
  **“Pipelines verlegen”**.

The selected project directory and UI language are stored in
`~/.config/victory-xmem/preferences.ini`. Project runtime settings remain in
the project's `run.conf`.

## Build a Debian package

On Debian, Debian Sid, or PikaOS:

```sh
sudo apt install gettext dpkg-dev python3-gi gir1.2-gtk-4.0 gir1.2-adw-1
bash debian/build-deb.sh
sudo apt install ./dist/victory-xmem-gui_0.1.0_all.deb
```

The package installs the desktop app only. It does not install the game,
Proton, Vulkan drivers, NVIDIA kernel modules, or project build dependencies.
Choose the existing xmem-Nvidia checkout in the app after installation.

No root privileges are needed to run the GUI. Project setup/build steps may
still require the same system tools and permissions as their shell scripts.
