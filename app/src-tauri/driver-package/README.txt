This folder is bundled into the installer as "driver-package".
If it contains reroute-audio.inf / .sys / .cat (a driver package signed for general Windows use), the app and
installer offer to install the Re-Route virtual audio devices. Fill it with:
  powershell -File ..\..\driver\tools\stage-driver-package.ps1
