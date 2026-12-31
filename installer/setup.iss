; What Inno Setup installs: the kit's installer\setup.iss, plus taking the place of Disk Viewer 1.0.0. The kit's
; build.ps1 compiles it and passes:
;   /DApp=<app.iss>  /DStage=<folder with exactly the files to install>  /DRemover=<the window without a package>
;   /DFolders=<the folders in it, each ended with |>
; People never see its pages: the window runs it silently.

#if !Defined(App) || !Defined(Stage) || !Defined(Remover) || !Defined(Folders)
  #error Compile with build.ps1
#endif

#include App

; None for an id with a brace, as ours: the app sets no AppUserModelID on its windows.
#define ShortcutId Pos("{", AppId) ? "" : AppId

; Version 1.0.0 was made by Tauri with NSIS. It registered itself under its name, wrote Software\<publisher>\<name>,
; and its WebView2 kept a cache in a folder named after the bundle identifier. Its files and shortcuts have the names
; of ours, so they are replaced in place and only those registry entries and that cache are left to remove. Its
; uninstaller is not run: silently it ends a running app without asking, and it deletes shortcuts and their pins.
#define OldPublisher "github"
#define OldBundle "io.github.iamswan.diskviewer"

[Setup]
AppId={#StringChange(AppId, "{", "{{")}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={code:AppFolder}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1809.
MinVersion=10.0.17763
DisableProgramGroupPage=yes
SetupIconFile={#AppIcon}
UninstallDisplayIcon={app}\{#AppExe}
; Not for file types: after an installation and after a removal Windows is told to read icons again. Without it an update
; with a new icon may leave the old one at 64 px and more.
ChangesAssociations=yes
OutputBaseFilename=package
Compression=lzma2/max
SolidCompression=yes
; window.iss closes the app.
CloseApplications=no

[Code]
const
  OldEntry = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#AppName}';
  OldMaker = 'Software\{#OldPublisher}';

{ The folder version 1.0.0 is registered in, or ''. }
function OldFolder: String;
var
  Exe, Dir: String;
begin
  Result := '';
  if RegQueryStringValue(HKCU, OldEntry, 'MainBinaryName', Exe) and (CompareText(Exe, '{#AppExe}') = 0)
    and RegQueryStringValue(HKCU, OldEntry, 'InstallLocation', Dir) then
    Result := RemoveBackslashUnlessRoot(RemoveQuotes(Dir));
end;

{ Where 1.0.0 is, if someone chose another folder for it. }
function AppFolder(Param: String): String;
begin
  Result := OldFolder;
  if (Result = '') or not FileExists(Result + '\{#AppExe}') then
    Result := ExpandConstant('{#AppDir}');
end;

{ In window.iss. }
function InUse(const Path: String): Boolean; forward;

{ Ends every process that runs this very file. A copy of it elsewhere goes on. }
procedure EndProcesses(const Path: String);
var
  Locator, Service, Found, Process: Variant;
  I: Integer;
begin
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    Found := Service.ExecQuery('SELECT * FROM Win32_Process WHERE Name = ''' + ExtractFileName(Path) + '''');
    for I := 0 to Found.Count - 1 do
    begin
      Process := Found.ItemIndex(I);
      { Null for a process of another user. }
      if not VarIsNull(Process.ExecutablePath) then
        if CompareText(Process.ExecutablePath, Path) = 0 then
        begin
          Log(Format('Ending %s, process %d', [Path, Integer(Process.ProcessId)]));
          Process.Terminate;
        end;
    end;
  except
    Log('Not every process was ended: ' + GetExceptionMessage);
  end;
end;

{ An AI model that is connected keeps the command line running, often unseen. It holds nothing that could be lost, so it is
  ended and not asked for. This runs before the check in window.iss, which still stops when the file stays in use. Not
  while the app is open: then nothing gets installed. }
<event('PrepareToInstall')>
function EndCommandLine(var NeedsRestart: Boolean): String;
var
  Cli: String;
  Tries: Integer;
begin
  Result := '';
  Cli := ExpandConstant('{app}\{#CliExe}');
  Tries := 0;
  { Again, as a client may start it anew. }
  while (Tries < 10) and InUse(Cli) and not InUse(ExpandConstant('{app}\{#AppExe}')) do
  begin
    EndProcesses(Cli);
    Sleep(200);
    Tries := Tries + 1;
  end;
end;

{ Only once our files are in place, so that a failed installation leaves 1.0.0 registered as it was. }
<event('CurStepChanged')>
procedure ForgetOldVersion(CurStep: TSetupStep);
var
  Old, Cache: String;
begin
  if CurStep <> ssPostInstall then
    Exit;
  Old := OldFolder;
  { One registered in another folder that still has the app is another installation. }
  if (Old = '') or ((CompareText(Old, ExpandConstant('{app}')) <> 0) and FileExists(Old + '\{#AppExe}')) then
    Exit;
  if not RegDeleteKeyIncludingSubkeys(HKCU, OldEntry) then
    Log('The entry of version 1.0.0 was not removed.');
  RegDeleteKeyIncludingSubkeys(HKCU, OldMaker + '\{#AppName}');
  RegDeleteKeyIfEmpty(HKCU, OldMaker);
  { DelTree removes a link without following it. }
  Cache := ExpandConstant('{localappdata}\{#OldBundle}');
  DelTree(Cache + '\EBWebView', True, True, True);
  RemoveDir(Cache);
end;

{ Whether the shortcut of this name in this folder, the desktop or the Start menu, leads to this installation. Only such
  a one is replaced or removed: another may lead to a portable copy or to another program. }
function IsOurShortcut(const Where: String): Boolean;
var
  Shell, Folder: Variant;
begin
  Result := False;
  if not FileExists(ExpandConstant(Where) + '\{#AppName}.lnk') then
    Exit;
  try
    { Not WScript.Shell, which garbles letters outside the code page of Windows. }
    Shell := CreateOleObject('Shell.Application');
    Folder := Shell.NameSpace(ExpandConstant(Where));
    Result := CompareText(Folder.ParseName('{#AppName}.lnk').GetLink.Path, ExpandConstant('{app}\{#AppExe}')) = 0;
  except
    Log('The shortcut was not read, so it stays: ' + GetExceptionMessage);
  end;
end;

{ Nothing of somebody else's has the name. Before it makes a shortcut, Inno Setup also deletes a .url and a .pif. }
function IsShortcutFree(const Where: String): Boolean;
var
  Name: String;
begin
  Name := ExpandConstant(Where) + '\{#AppName}';
  Result := not FileExists(Name + '.url') and not FileExists(Name + '.pif')
    and (not FileExists(Name + '.lnk') or IsOurShortcut(Where));
end;

procedure RemoveOurShortcut(const Where: String);
begin
  if IsOurShortcut(Where) then
    DeleteFile(ExpandConstant(Where) + '\{#AppName}.lnk');
end;

<event('CurUninstallStepChanged')>
procedure RemoveShortcuts(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveOurShortcut('{autoprograms}');
    RemoveOurShortcut('{autodesktop}');
  end;
end;

[Tasks]
Name: "desktopicon"; Description: "Desktop shortcut"

[InstallDelete]
; The switch was turned off for an update.
Type: files; Name: "{autodesktop}\{#AppName}.lnk"; Tasks: not desktopicon; Check: IsOurShortcut('{autodesktop}')

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[UninstallDelete]
; Inno Setup leaves a folder it did not make, such as the one version 1.0.0 left.
Type: dirifempty; Name: "{app}"

[Icons]
; Both are removed by the code above: Inno Setup would remove whatever has the name by then.
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#ShortcutId}"; \
  Check: IsShortcutFree('{autoprograms}'); Flags: uninsneveruninstall
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#ShortcutId}"; Tasks: desktopicon; \
  Check: IsShortcutFree('{autodesktop}'); Flags: uninsneveruninstall

#include "..\vendor\blood-ui-kit\installer\window.iss"
