; SWPL Windows installer (Inno Setup).
;
; Build:
;   ISCC.exe /DAppVersion=<version> /DStageDir=<stage-dir> /DOutputDir=<out-dir> \
;            packaging\windows\swpl.iss
; The stage dir must contain bin\swpl.exe and share\swpl\stdlib\.
; NOTE: pass ABSOLUTE paths for StageDir/OutputDir. Inno Setup resolves
; relative paths against this script's directory (packaging\windows\),
; not the caller's working directory.
; Defaults below allow compiling from the repo root after
; `cargo build --release` with a manually staged tree in `stage\`.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef StageDir
  #define StageDir "stage"
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
AppId={{8F3E2A6D-5C4B-4E1F-9A2D-7B6C5E4F3A21}
AppName=SWPL
AppVersion={#AppVersion}
AppPublisher=silentwolfproject
AppPublisherURL=https://github.com/silentwolfproject/swpl-core
AppSupportURL=https://github.com/silentwolfproject/swpl-core/issues
DefaultDirName={autopf}\SWPL
DefaultGroupName=SWPL
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=swpl-{#AppVersion}-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
UninstallDisplayIcon={app}\bin\swpl.exe

[Files]
Source: "{#StageDir}\bin\swpl.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "{#StageDir}\share\swpl\stdlib\*"; DestDir: "{app}\share\swpl\stdlib"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\SWPL"; Filename: "{app}\bin\swpl.exe"

[Code]
// Add the install bin directory to the system PATH (HKLM) if not already present.
// (A Pascal brace comment must not contain braces: the "{app}" constant
// in a comment would terminate the comment early and break compilation.)
procedure CurStepChanged(CurStep: TSetupStep);
var
  Paths: string;
  BinDir: string;
  LowerPaths: string;
begin
  if CurStep = ssPostInstall then begin
    BinDir := ExpandConstant('{app}\bin');
    if RegQueryStringValue(HKLM, 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment', 'Path', Paths) then begin
      LowerPaths := Lowercase(Paths);
      if Pos(Lowercase(BinDir), LowerPaths) = 0 then begin
        Paths := Paths + ';' + BinDir;
        RegWriteStringValue(HKLM, 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment', 'Path', Paths);
      end;
    end;
  end;
end;
