# Setting up a Windows 11 VM to test Lumen

Why a VM: Windows 11's Smart App Control blocks the unsigned build scripts cargo compiles
and runs (`os error 4551`, see `testing-on-windows.md` section 4c). In a throwaway VM you
can switch it off without touching your real PC, and Lumen's first runs, which hide the
taskbar and watch every window, happen somewhere a snapshot can undo them.

Pick the host that matches your hardware:

| You have | Use | Guest arch |
|---|---|---|
| Windows 11 **Pro**, Enterprise or Education, 16 GB RAM or more | **Hyper-V** (built in, free) | x64 |
| Windows 11 **Home** | **VirtualBox** (free) | x64 |
| Apple Silicon Mac | **UTM** (free) | ARM64 |

Hyper-V is not in Home. x64 is the better choice when you have it, because that is what
most users run. The ARM64 guest on a Mac is a fully supported target too: CI builds it.

Give the VM **4 CPU cores, 8 GB RAM and an 80 GB disk**. Rust builds are hungry, and the
first one compiles a few hundred crates.

---

## 1. Create the VM

You need a Windows 11 installer ISO from Microsoft. It is free to download and installs
without a licence key; an unactivated Windows 11 works, with a watermark.

### Hyper-V (Windows 11 Pro)

1. Enable it from an **administrator** PowerShell, then reboot:

   ```powershell
   Enable-WindowsOptionalFeature -Online -FeatureName Microsoft-Hyper-V -All
   ```

   If it complains about virtualization, enable "Intel VT-x" or "SVM Mode" in the BIOS.
2. Download the x64 ISO from microsoft.com/software-download/windows11.
3. Hyper-V Manager -> **Quick Create** -> **Local installation source** -> pick the ISO.
   Quick Create makes a generation 2 VM; if the installer says the PC cannot run Windows 11,
   open the VM's Settings -> Security and tick **Enable Trusted Platform Module**.
4. Before first boot: Settings -> Processor 4, Memory 8192 MB.

### VirtualBox (Windows 11 Home)

Version 7.0 or newer. It bypasses the TPM and Secure Boot checks for Windows 11 guests by
itself. New VM -> pick the ISO -> **tick "Skip Unattended Installation"** -> 8192 MB RAM,
4 CPUs, 80 GB disk. Expect it to be slower than Hyper-V.

### UTM (Apple Silicon Mac)

1. Install UTM from mac.getutm.app, or `brew install --cask utm`.
2. Download the **ARM64** ISO from microsoft.com/software-download/windows11arm64.
3. UTM -> Create a New Virtual Machine -> **Virtualize** -> **Windows**. Tick
   **Install Windows 10 or higher**, select the ISO, and tick **Install drivers and SPICE
   tools** so clipboard sharing and drag and drop work. 8192 MB RAM, 4 cores, 80 GB.

---

## 2. Inside the VM, in this order

**a. Turn Smart App Control off, first.** A fresh Windows 11 install often starts with it in
evaluation mode, and it will block everything below. Windows Security -> App & browser
control -> Smart App Control settings -> **Off**. This is the whole reason for the VM, so
do it before anything else. It is irreversible in the sense that matters on a real PC and
irrelevant on a disposable one.

**b. Install the C++ build tools.** In PowerShell:

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

On the **ARM64 VM** add the ARM64 tools to that command, inside the same quotes:
`--add Microsoft.VisualStudio.Component.VC.Tools.ARM64`.

**c. Install Rust and Git**, then close the terminal and open a new one:

```powershell
winget install Rustlang.Rustup Git.Git
```

**d. Get the code in.** Best: push the repository to a private GitHub repo from the machine
that has it, and `git clone` it in the VM. That also switches on CI, which builds and tests
on real Windows for free.

With no remote, use a bundle. On the machine that has the repo:

```
git bundle create <full path>\lumen.bundle --all
```

Get the file into the VM (Hyper-V: enhanced session copy and paste; VirtualBox: shared
folder or drag and drop; UTM: drag and drop onto the window), then clone it **using its
full path**, as in section 2 of `testing-on-windows.md`:

```powershell
git clone C:\Users\<you>\Desktop\lumen.bundle lumen
```

**e. Take a snapshot now**, before Lumen has touched anything. Hyper-V: Checkpoint.
VirtualBox: Take Snapshot. UTM: Clone the VM, or Take Snapshot on a QEMU-backed one.
When Lumen has left the VM in a strange state, you roll back instead of debugging it.

**f. Run the check script:**

```powershell
cd lumen
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts\windows-check.ps1
```

Its preflight now checks the right C++ component for your architecture. Then follow
section 4 of `testing-on-windows.md`: the taskbar, the tray icon, the panic hotkey, and
the Explorer-restart test.

---

## Driving the UTM VM from the Mac terminal

UTM 5 installs `utmctl` (verified: `exec`, `file push`/`pull`, `snapshot`, `start`, `stop`,
`ip-address`). It works through the **guest agent**, which is part of UTM's Windows guest
tools. Inside Windows, open the extra drive the wizard attached (the "UTM Guest Tools" CD),
run `utm-guest-tools-*.exe`, then reboot. Name the VM `lumen-win11`, so the commands below
match.

```bash
utmctl start lumen-win11
```

```bash
utmctl exec lumen-win11 --cmd cmd.exe /c ver
```

`exec` returns the guest command's exit code, so a failed build fails the host command.
Files travel over stdin and stdout, which suits a git bundle or a log:

```bash
utmctl file push lumen-win11 'C:\Users\Public\lumen.bundle' < lumen.bundle
```

```bash
utmctl snapshot create lumen-win11 --name clean-toolchain
```

Smart App Control has no command-line off switch that works while it is on, so that one step
is done by clicking through Windows Security inside the VM. After it, the state can be read
back with `exec` (`VerifiedAndReputablePolicyState` under
`HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy`, where 0 means off).

---

### Helper scripts (all in `scripts/vm/`, all take the VM name from `LUMEN_VM`, default `lumen-win11`)

| Script | Does |
|---|---|
| `vmrun.sh '<cmd>'` | run a `cmd.exe` line as user `lumen` in the desktop session; `-s` runs it as SYSTEM |
| `sync-to-vm.sh` | copy the working tree into `C:\Users\lumen\lumen` (keeps the guest's `target\`) |
| `vmshot.sh out.png` | screenshot the VM |
| `vmtype.sh 'text'` / `vmtype.sh -k l control option shift` | type a line, or send one key with modifiers |
| `vmclick.sh x y [right]` | click at screen pixels (1024×768 with `virtio-ramfb`) |

Gotchas: never put a `)` in a `vmrun.sh` command (it closes the helper's block), and never chain
after `if exist …` on one line. Both are written up in `knowledge.md` §18.

---

## Building the Windows ARM64 ISO on the Mac (UUP dump)

Microsoft's download page refuses automated access, so the ISO can be assembled locally
from Microsoft's own update servers with the UUP dump converter. What was done and why it is
safe enough to repeat:

- The file list is requested from the uupdump.net API; every file URL points at
  `tlu.dl.delivery.mp.microsoft.com` and carries a checksum.
- The converter (`convert.sh`) is downloaded at a pinned git commit and checked against a
  pinned SHA-256 before it runs. Read the package scripts before running them.
- Tools: `brew install aria2 cabextract wimlib cdrtools hivex`.
- The converter also demands `chntpw`, which Homebrew core does not carry. It is packaged
  only in a personal third-party tap that depends on end-of-life OpenSSL 1.0, so
  `scripts/vm/shims/chntpw` stands in for it. It supports exactly the converter's command
  script (two REG_SZ values in the boot image's SOFTWARE hive), refuses anything else, and
  re-reads what it wrote through `hivexget`, because the converter ignores its exit status.
  Put `scripts/vm/shims` on PATH for the conversion run only.

**Verified result (2026-12-01).** The build produced `26100.1_PROFESSIONAL_ARM64_EN-US.ISO`
(4.25 GB, ISO 9660, bootable). Mounted read-only, `boot.wim` image 1's SOFTWARE hive reads back
`SystemRoot = X:\$Windows.~bt\Windows` and `InstRoot = X:\$Windows.~bt` through `hivexget`, so
the shim's write path works on a real hive. `install.wim` holds one image, **named
"Windows 11 Professional"** (edition `Professional`, ARM64, build 26100). Use that exact name
in an answer file; "Windows 11 Pro" does not match.

Two things to know. The ISO is the **24H2 base image (26100.1)**: the converter applies
updates only on Windows, so Windows Update brings it current after install. And aria2 can
fail on a file it already has in full ("Got EOF from the server") because it tries to resume
past the end; download that one file with `curl`, check it against the SHA-1 in the aria2
script, put it in `UUPs/`, delete its `.aria2` control file, and re-run.

---

## What a VM cannot tell you

Real touchpad gestures (Phase 5), GPU and refresh-rate behaviour (the dock renderer), true
multi-monitor behaviour, and performance on real hardware. All of Phase 1 is testable in a VM.
