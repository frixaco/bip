; Bip Windows Installer (Inno Setup 6)
; Invoked by scripts/package.ps1 -Installer

#ifndef AppName
  #define AppName "Bip"
#endif
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef AppBuild
  #define AppBuild "1"
#endif
#ifndef AppId
  #define AppId "com.frixaco.bip"
#endif
#ifndef AppArch
  #define AppArch "x86_64"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\out\Bip"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\out"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "Bip-" + AppVersion + "-windows-" + AppArch + "-setup"
#endif
#ifndef IconFile
  #define IconFile SourceDir + "\nsh\icon.ico"
#endif
#ifndef LicenseFile
  #define LicenseFile "..\..\LICENSE"
#endif

#define AppExeName AppName + ".exe"
#define AppPublisher "frixaco"
#define AppURL "https://github.com/frixaco/bip"

; Strip any semver -prerelease or +build suffix for numeric Windows VersionInfoVersion.
#define NumericVersion AppVersion
#if Pos("-", NumericVersion) > 0
  #define NumericVersion Copy(NumericVersion, 1, Pos("-", NumericVersion) - 1)
#endif
#if Pos("+", NumericVersion) > 0
  #define NumericVersion Copy(NumericVersion, 1, Pos("+", NumericVersion) - 1)
#endif

[Setup]
; Stable GUID for Bip on Windows so upgrades cleanly replace in place.
AppId={{8E9E4C53-6C2B-4E1A-A6D7-2C7C3B1F09E1}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
VersionInfoVersion={#NumericVersion}.{#AppBuild}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}
VersionInfoDescription={#AppName} Installer

; Per-user install by default (no UAC needed, enables in-place OTA updates).
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no

#if AppArch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0.22000

LicenseFile={#LicenseFile}
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}

OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic

; Notify Windows Explorer and terminals about bip:// and PATH changes.
ChangesAssociations=yes
ChangesEnvironment=yes

; Close running Bip cleanly before upgrading or uninstalling.
CloseApplications=force
CloseApplicationsFilter=*.exe
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Start {#AppName} automatically when I sign in to Windows"; GroupDescription: "Additional options:"; Flags: checkedonce
Name: "addpath"; Description: "Add the `bip` CLI to PATH"; GroupDescription: "Additional options:"; Flags: checkedonce
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional options:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"; AppUserModelID: "{#AppId}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; AppUserModelID: "{#AppId}"; Tasks: desktopicon

[Registry]
; Custom bip:// deep link URL scheme
Root: HKA; Subkey: "Software\Classes\bip"; ValueType: string; ValueName: ""; ValueData: "URL:Bip Protocol"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\bip"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\bip\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExeName},0"
Root: HKA; Subkey: "Software\Classes\bip\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""

; App Paths registration (enables Win+R -> Bip and ShellExecute lookup)
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#AppExeName}"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExeName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#AppExeName}"; ValueType: string; ValueName: "Path"; ValueData: "{app};{app}\bin"

; Start at Login (matches HKA install scope: HKCU per-user, HKLM machine-wide)
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExeName}"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
const
  EnvKeyUser = 'Environment';
  EnvKeyMachine = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  RunSubkey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function EnvRootKey: Integer;
begin
  if IsAdminInstallMode then
    Result := HKEY_LOCAL_MACHINE
  else
    Result := HKEY_CURRENT_USER;
end;

function EnvSubKey: string;
begin
  if IsAdminInstallMode then
    Result := EnvKeyMachine
  else
    Result := EnvKeyUser;
end;

function NormalizeDir(const S: string): string;
begin
  Result := Trim(S);
  while (Length(Result) >= 2) and (Result[1] = '"') and (Result[Length(Result)] = '"') do
    Result := Trim(Copy(Result, 2, Length(Result) - 2));
  while (Length(Result) > 1) and (Result[Length(Result)] = '\') do
    Delete(Result, Length(Result), 1);
  Result := Lowercase(Result);
end;

procedure AddDirToPath(const DirToAdd: string);
var
  CurrentPath, NormTarget, Token, Remaining: string;
  SepPos: Integer;
  Found: Boolean;
begin
  if not RegQueryStringValue(EnvRootKey, EnvSubKey, 'Path', CurrentPath) then
    CurrentPath := '';

  NormTarget := NormalizeDir(DirToAdd);
  Found := False;
  Remaining := CurrentPath;

  while Remaining <> '' do
  begin
    SepPos := Pos(';', Remaining);
    if SepPos > 0 then
    begin
      Token := Copy(Remaining, 1, SepPos - 1);
      Delete(Remaining, 1, SepPos);
    end
    else
    begin
      Token := Remaining;
      Remaining := '';
    end;
    if NormalizeDir(Token) = NormTarget then
    begin
      Found := True;
      Break;
    end;
  end;

  if not Found then
  begin
    if (CurrentPath <> '') and (CurrentPath[Length(CurrentPath)] <> ';') then
      CurrentPath := CurrentPath + ';';
    CurrentPath := CurrentPath + DirToAdd;
    RegWriteExpandStringValue(EnvRootKey, EnvSubKey, 'Path', CurrentPath);
  end;
end;

procedure RemoveDirFromPath(const DirToRemove: string);
var
  CurrentPath, NewPath, NormTarget, Token, Remaining: string;
  SepPos: Integer;
  Changed: Boolean;
begin
  if not RegQueryStringValue(EnvRootKey, EnvSubKey, 'Path', CurrentPath) then
    Exit;

  NormTarget := NormalizeDir(DirToRemove);
  NewPath := '';
  Remaining := CurrentPath;
  Changed := False;

  while Remaining <> '' do
  begin
    SepPos := Pos(';', Remaining);
    if SepPos > 0 then
    begin
      Token := Copy(Remaining, 1, SepPos - 1);
      Delete(Remaining, 1, SepPos);
    end
    else
    begin
      Token := Remaining;
      Remaining := '';
    end;

    if NormalizeDir(Token) = NormTarget then
    begin
      Changed := True;
    end
    else if Trim(Token) <> '' then
    begin
      if NewPath <> '' then
        NewPath := NewPath + ';';
      NewPath := NewPath + Token;
    end;
  end;

  if Changed then
    RegWriteExpandStringValue(EnvRootKey, EnvSubKey, 'Path', NewPath);
end;

procedure RemoveOwnedLoginEntryFrom(const RootKey: Integer);
var
  Existing, Expected, ExpectedUnquoted: string;
begin
  if RegQueryStringValue(RootKey, RunSubkey, '{#AppName}', Existing) then
  begin
    ExpectedUnquoted := Lowercase(ExpandConstant('{app}\{#AppExeName}'));
    Expected := '"' + ExpectedUnquoted + '"';
    if (Lowercase(Trim(Existing)) = Expected) or
       (Lowercase(Trim(Existing)) = ExpectedUnquoted) then
      RegDeleteValue(RootKey, RunSubkey, '{#AppName}');
  end;
end;

procedure RemoveOwnedLoginEntry;
begin
  RemoveOwnedLoginEntryFrom(EnvRootKey);
  if IsAdminInstallMode then
    RemoveOwnedLoginEntryFrom(HKEY_CURRENT_USER);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addpath') then
    AddDirToPath(ExpandConstant('{app}\bin'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveDirFromPath(ExpandConstant('{app}\bin'));
    RemoveOwnedLoginEntry;
  end;
end;
