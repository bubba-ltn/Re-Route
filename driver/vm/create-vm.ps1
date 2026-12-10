<#
Creates the disposable Windows 11 test VM for the driver (VirtualBox). Idempotent: skips if it exists.
Windows is installed afterwards with install-windows.ps1 once you've downloaded a Windows 11 ISO.
#>
$ErrorActionPreference = "Stop"
$vbm = "C:\Program Files\Oracle\VirtualBox\VBoxManage.exe"
$name = "ReRouteTest"
$base = Join-Path $PSScriptRoot "..\_vm\vms" | ForEach-Object { New-Item -ItemType Directory -Force $_ | Select-Object -ExpandProperty FullName }
$pkg  = (Resolve-Path (Join-Path $PSScriptRoot "..\_build\package")).Path

if (& $vbm list vms | Select-String "`"$name`"") { Write-Host "VM '$name' already exists"; return }

& $vbm createvm --name $name --ostype Windows11_64 --basefolder $base --register | Out-Host
& $vbm modifyvm $name --memory 8192 --cpus 4 --firmware efi --tpm-type 2.0 --graphicscontroller vboxsvga --vram 128 `
      --audio-driver default --audio-controller hda --audio-enabled on --audio-out on --audio-in off `
      --nic1 nat --rtc-use-utc on --clipboard-mode bidirectional | Out-Host
$disk = Join-Path $base "$name\$name.vdi"
& $vbm createmedium disk --filename $disk --size 81920 --format VDI | Out-Host
& $vbm storagectl $name --name SATA --add sata --controller IntelAhci --portcount 2 | Out-Host
& $vbm storageattach $name --storagectl SATA --port 0 --device 0 --type hdd --medium $disk | Out-Host
# The signed driver package, read-only inside the guest (needs Guest Additions, installed by the unattended setup).
& $vbm sharedfolder add $name --name ReRouteDrop --hostpath $pkg --readonly --automount --auto-mount-point R: | Out-Host
Write-Host "VM '$name' created in $base"
