
# VIctory xmem desktop app

GTK4/libadwaita front-end for the existing project scripts. It does not replace
or reimplement `run.sh`, `setup.sh`, or `build.sh`.

## Features

- Start the game, prepare shaders, warm pipelines, and run system diagnostics.
- Run project setup/repair and build the diagnostics profile.
- The Debian package includes the complete project source and scripts. On
  first launch, the GUI creates a writable copy in
  `~/.local/share/victory-xmem/project` and selects it automatically.
- Package upgrades refresh the managed source files while preserving
  `run.conf`, downloaded dependencies (`deps/`), runtime data (`local/`),
  and build output (`target/`).
- Select a separate game dump folder and configure Proton, NVIDIA logging,
  queue telemetry, and language.
- Stream task output into the GUI and cancel a running task.

The selected project directory and UI language are stored in
`~/.config/victory-xmem/preferences.ini`. Project runtime settings remain in
the selected project's `run.conf`.

## Build a Debian package

On Debian, Debian Sid, or PikaOS:

```sh
sudo apt install gettext dpkg-dev python3-gi gir1.2-gtk-4.0 gir1.2-adw-1
bash debian/build-deb.sh
sudo apt install ./dist/victory-xmem-gui_0.3.0_all.deb
```

The package supplies the application and project files; it does not bundle
large third-party toolchains or proprietary components. The first setup still
downloads/builds the pinned project dependencies. If required system build
tools are missing, setup requests administrator authorization through
PolicyKit (`pkexec`) and installs the distribution packages automatically on
Debian/Ubuntu, Arch, and Fedora. It does not install a game dump, Steam/Proton,
Vulkan drivers, or NVIDIA kernel modules. The user
must explicitly accept Microsoft's Windows SDK/MSVC license before those
components are fetched.

Do not launch the GUI with `sudo`: it runs as the logged-in user so settings
and project files retain the correct ownership. Only system package installation
is elevated through PolicyKit. Project setup/build steps run as the logged-in
user and keep their mutable files in the per-user workspace.
