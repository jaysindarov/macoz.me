-- Create the Macoz test VM in UTM: Windows 11 ARM64, UEFI + TPM, hardware accelerated.
-- usage: osascript create-utm-vm.applescript <windows.iso> <tools-and-answer.iso> [name]
--
-- Drive order matters: the Windows ISO first (the only bootable disc), the tools+answer disc
-- second (Setup finds Autounattend.xml on it), the empty system disk last. The system disk is
-- NVMe and the discs are USB because Windows ships drivers for both: nothing has to be loaded
-- during Setup.
on run argv
	set winISO to POSIX file (item 1 of argv)
	set toolsISO to POSIX file (item 2 of argv)
	set vmName to "lumen-win11"
	if (count of argv) > 2 then set vmName to item 3 of argv

	tell application "UTM"
		set vm to make new virtual machine with properties {backend:qemu, configuration:{name:vmName, architecture:"aarch64", machine:"virt", memory:12288, cpu cores:6, hypervisor:true, uefi:true, tpm:true, drives:{{removable:true, interface:USB, source:winISO}, {removable:true, interface:USB, source:toolsISO}, {guest size:102400, interface:NVMe}}}}
		return id of vm
	end tell
end run
