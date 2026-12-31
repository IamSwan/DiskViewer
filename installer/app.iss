; Everything the installer knows about the app. Inno Setup reads this file, and so does the kit's build.ps1 for the
; window, which is why each line is a plain `#define Name "text"`.

#define AppName "Disk Viewer"
; The kit's build.ps1 -Version and -Icon come before these two.
#ifndef AppVersion
  #define AppVersion "2.0.0"
#endif
#ifndef AppIcon
  #define AppIcon "..\app\icon.ico"
#endif
; The publisher in the settings of Windows. Version 1.0.0 said "github" there, see OldPublisher in setup.iss.
#define AppPublisher "IamSwan"
; Never change it: a new one would install beside the old version.
#define AppId "{ABD58924-C532-41FC-932D-18CE3D1CBC65}"
#define AppExe "disk-viewer.exe"
; The command line and MCP server. An installation ends it when it runs.
#define CliExe "disk-viewer-cli.exe"

; Where version 1.0.0 was installed too: MCP configs point at disk-viewer-cli.exe in it. The data folder holds the saved
; scans.
#define AppDir "{localappdata}\Disk Viewer"
#define DataDir "{localappdata}\DiskViewer"

; The app has no argument that ends it: people are asked to close it.
#define QuitArgument ""

; The task in setup.iss. On at the first installation, as in version 1.0.0.
#define Switch1 "desktopicon | on | Desktop shortcut"
#define Switch2 ""

; Only shown with a QuitArgument.
#define WaitText "This can take a moment."
; After the installation.
#define DoneText "You'll find it in the Start menu."
; The two choices when it is removed.
#define KeepText "Your saved scans stay, for when you install it again."
#define DeleteText "Your saved scans are deleted. This can't be undone."
