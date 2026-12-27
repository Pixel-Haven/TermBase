; TermBase Native Windows Installer (Inno Setup 6)
; Builds TermBase-<version>-windows-x86_64-setup.exe
; Installs the native WinUI 3 GUI (TermBase.exe), Rust FFI core (tb_ffi.dll),
; self-contained WinUI 3 / .NET 9 runtime, CLI/MCP server (cli\termbase.exe),
; Start Menu & Desktop shortcuts, app.termbase:// OAuth URI handler, and optional PATH entry.

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist-win-stage"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist-windows"
#endif
#ifndef IconFile
  #define IconFile "..\..\brand\icons\generated\TermBase.ico"
#endif
#ifndef LicenseFile
  #define LicenseFile "..\..\LICENSE"
#endif

[Setup]
AppId={{B48E4D31-7A2C-4E91-9A5E-6D38A1E73C12}
AppName=TermBase
AppVersion={#MyAppVersion}
AppVerName=TermBase {#MyAppVersion}
AppPublisher=Pixel Haven
AppPublisherURL=https://termbase.app
AppSupportURL=https://docs.termbase.app
AppUpdatesURL=https://termbase.app/#downloads
DefaultDirName={autopf}\TermBase
DefaultGroupName=TermBase
AllowNoIcons=yes
LicenseFile={#LicenseFile}
OutputDir={#OutputDir}
OutputBaseFilename=TermBase-{#MyAppVersion}-windows-x86_64-setup
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\TermBase.exe
UninstallDisplayName=TermBase
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addtopath"; Description: "Add TermBase CLI (termbase.exe) to PATH"; GroupDescription: "Command-line tools"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\TermBase"; Filename: "{app}\TermBase.exe"; IconFilename: "{app}\TermBase.ico"
Name: "{autodesktop}\TermBase"; Filename: "{app}\TermBase.exe"; IconFilename: "{app}\TermBase.ico"; Tasks: desktopicon

[Registry]
; Register app.termbase:// custom URL scheme for OAuth2 PKCE Sign-In callbacks
Root: HKA; Subkey: "Software\Classes\app.termbase"; ValueType: string; ValueName: ""; ValueData: "URL:TermBase Protocol"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\app.termbase"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\app.termbase\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\TermBase.exe"",0"
Root: HKA; Subkey: "Software\Classes\app.termbase\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\TermBase.exe"" ""%1"""

[Run]
Filename: "{app}\TermBase.exe"; Description: "{cm:LaunchProgram,TermBase}"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string; CurrentPath: string): Boolean;
var
  OrigPath: string;
begin
  OrigPath := ';' + Lowercase(CurrentPath) + ';';
  Result := Pos(';' + Lowercase(Param) + ';', OrigPath) = 0;
end;

procedure AddCliToPath();
var
  CliDir, EnvKey, CurPath: string;
  RootKey: Integer;
begin
  CliDir := ExpandConstant('{app}\cli');
  if IsAdminInstallMode then
  begin
    RootKey := HKEY_LOCAL_MACHINE;
    EnvKey := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  end
  else
  begin
    RootKey := HKEY_CURRENT_USER;
    EnvKey := 'Environment';
  end;

  if not RegQueryStringValue(RootKey, EnvKey, 'Path', CurPath) then
    CurPath := '';

  if NeedsAddPath(CliDir, CurPath) then
  begin
    if (Length(CurPath) > 0) and (CurPath[Length(CurPath)] <> ';') then
      CurPath := CurPath + ';';
    CurPath := CurPath + CliDir;
    RegWriteExpandStringValue(RootKey, EnvKey, 'Path', CurPath);
  end;
end;

procedure RemoveCliFromPath();
var
  CliDir, EnvKey, CurPath, SearchStr, LowerPath: string;
  RootKey, P: Integer;
begin
  CliDir := ExpandConstant('{app}\cli');
  if IsAdminInstallMode then
  begin
    RootKey := HKEY_LOCAL_MACHINE;
    EnvKey := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  end
  else
  begin
    RootKey := HKEY_CURRENT_USER;
    EnvKey := 'Environment';
  end;

  if not RegQueryStringValue(RootKey, EnvKey, 'Path', CurPath) then
    Exit;

  LowerPath := ';' + Lowercase(CurPath) + ';';
  SearchStr := ';' + Lowercase(CliDir) + ';';
  P := Pos(SearchStr, LowerPath);
  if P > 0 then
  begin
    Delete(CurPath, P, Length(CliDir) + 1);
    while (Length(CurPath) > 0) and (CurPath[Length(CurPath)] = ';') do
      Delete(CurPath, Length(CurPath), 1);
    RegWriteExpandStringValue(RootKey, EnvKey, 'Path', CurPath);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddCliToPath();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveCliFromPath();
end;
