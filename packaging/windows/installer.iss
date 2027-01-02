; The Windows installer. It installs for the current user only, without administrator
; rights, in a folder the program can write to: updates from inside the app keep working.
;
;   iscc /DArch=x64 /DAppVersion=0.3.0 /DProgram=C:\path\apple-music-rust.exe ^
;        /DOutput=C:\path\dist packaging\windows\installer.iss
;
; Needs Inno Setup 6.3 or later.

#ifndef Arch
  #error Arch is x64 or arm64
#endif
#ifndef AppVersion
  #error AppVersion is missing
#endif
#ifndef Program
  #error Program is missing
#endif
#ifndef Output
  #define Output "."
#endif

#define Name "Apple Music Rust"
#define Exe "apple-music-rust.exe"
#define Page "https://github.com/cheditx/apple-music-rust"
#define HasLanguage(str File) FileExists(AddBackslash(CompilerPath) + "Languages\" + File + ".isl")

[Setup]
; Never change it: updates and the entry in Installed apps are found by it, also by
; crates/am-ui/src/installed.rs.
AppId={{7C0E5B0B-3F0A-4B55-9E1C-5B8A2F6D41A7}
AppName={#Name}
AppVersion={#AppVersion}
AppVerName={#Name} {#AppVersion}
AppPublisherURL={#Page}
AppSupportURL={#Page}/issues
AppUpdatesURL={#Page}/releases
UninstallDisplayName={#Name}
UninstallDisplayIcon={app}\{#Exe}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0
; The program holds it while it is open: see `mark_running` in link_handler.rs.
AppMutex=AppleMusicRust.Running
RestartApplications=no
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\..\crates\am-app\app-icon.ico
OutputDir={#Output}
OutputBaseFilename=apple-music-rust-windows-{#Arch}-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#if HasLanguage("Italian")
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
#endif
#if HasLanguage("ChineseSimplified")
Name: "zhhans"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif
#if HasLanguage("ChineseTraditional")
Name: "zhhant"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"
#endif
#if HasLanguage("Japanese")
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
#endif
#if HasLanguage("Spanish")
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
#endif
#if HasLanguage("French")
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
#endif
#if HasLanguage("German")
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
#endif
#if HasLanguage("Russian")
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
#endif
#if HasLanguage("BrazilianPortuguese")
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
#endif
#if HasLanguage("Korean")
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
#endif
#if HasLanguage("Turkish")
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; The program may have updated itself since: what the installer brings always wins.
Source: "{#Program}"; DestDir: "{app}"; DestName: "{#Exe}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Exe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; What updates from inside the app leave beside it. Settings, session and downloads
; are in other folders and stay.
Type: files; Name: "{app}\{#Exe}.old"
Type: files; Name: "{app}\{#Exe}.*new"

[Code]
const
  LinkClass = 'Software\Classes\AppleMusicRust.Link';
  LinkApp = 'Software\AppleMusicRust';
  RegisteredApps = 'Software\RegisteredApplications';

{ What `register` in link_handler.rs wrote, unless the links open in another copy
  of the program. }
procedure RemoveLinks;
var
  Command, Program_: String;
begin
  Program_ := '"' + ExpandConstant('{app}\{#Exe}') + '"';
  if not RegQueryStringValue(HKCU, LinkClass + '\shell\open\command', '', Command) then
    Exit;
  if CompareText(Copy(Command, 1, Length(Program_)), Program_) <> 0 then
    Exit;
  RegDeleteKeyIncludingSubkeys(HKCU, LinkClass);
  RegDeleteKeyIncludingSubkeys(HKCU, LinkApp + '\Capabilities');
  RegDeleteKeyIfEmpty(HKCU, LinkApp);
  RegDeleteValue(HKCU, RegisteredApps, '{#Name}');
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usUninstall then
    RemoveLinks;
end;
