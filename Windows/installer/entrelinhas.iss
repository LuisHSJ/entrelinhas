; Entrelinhas para Windows — script do instalador (Inno Setup 6)
; Built via Windows/scripts/package_windows.ps1

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif

#ifndef DistDir
  #define DistDir "..\dist\Entrelinhas"
#endif

#ifndef OutputDir
  #define OutputDir "..\release"
#endif

#define AppName "Entrelinhas"
#define AppPublisher "Entrelinhas"
#define AppURL "https://github.com/LuisHSJ/entrelinhas"
#define AppExeName "entrelinhas.exe"
#define WebView2ClientGuid "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
#define WebView2BootstrapperURL "https://go.microsoft.com/fwlink/p/?LinkId=2124703"

[Setup]
; Its own id: Resonant's was {8D4F6C2B-…}, and sharing it would install one over the other.
AppId={{7AF7A398-089B-4F30-9D64-3EEB4762DDFB}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
PrivilegesRequired=lowest
OutputDir={#OutputDir}
OutputBaseFilename=Entrelinhas-{#AppVersion}-x64-setup
SetupIconFile=..\assets\entrelinhas.ico
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
CloseApplications=force
CloseApplicationsFilter={#AppExeName},llama-server.exe
RestartApplications=no
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}
VersionInfoDescription=Instalador do Entrelinhas para Windows
VersionInfoCompany={#AppPublisher}

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Messages]
WelcomeLabel2=Ouve, transcreve e traduz.%n%nIsto instalará o [name/ver] no seu computador.%n%nÉ recomendado que você feche todos os outros aplicativos antes de continuar.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#DistDir}\entrelinhas.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\DirectML.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\sherpa-onnx-c-api.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\sherpa-onnx-cxx-api.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\onnxruntime.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\onnxruntime_providers_shared.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\vcruntime140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\vcruntime140_1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\msvcp140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\msvcp140_1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#DistDir}\transcribe\*"; DestDir: "{app}\transcribe"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#DistDir}\llama\*"; DestDir: "{app}\llama"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#DistDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#DistDir}\assets\*"; DestDir: "{app}\assets"; Excludes: "app.manifest"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
; Links entrelinhas:// (the app also registers it at launch; this cleans it up on uninstall).
Root: HKCU; Subkey: "Software\Classes\entrelinhas"; ValueType: string; ValueName: ""; ValueData: "URL:Entrelinhas Protocol"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\entrelinhas"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\entrelinhas\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"",0"
Root: HKCU; Subkey: "Software\Classes\entrelinhas\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --open-url ""%1"""

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
function IsWebView2Installed(): Boolean;
var
  Version: String;
begin
  Result := False;
  if RegQueryStringValue(HKEY_LOCAL_MACHINE, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{#WebView2ClientGuid}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0') then
  begin
    Result := True;
    Exit;
  end;
  if RegQueryStringValue(HKEY_LOCAL_MACHINE, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{#WebView2ClientGuid}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0') then
  begin
    Result := True;
    Exit;
  end;
  if RegQueryStringValue(HKEY_CURRENT_USER, 'Software\Microsoft\EdgeUpdate\Clients\{#WebView2ClientGuid}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0') then
  begin
    Result := True;
    Exit;
  end;
end;

procedure ShowWebView2ManualHint();
begin
  if not WizardSilent then
  begin
    MsgBox(
      'O Entrelinhas precisa do Microsoft Edge WebView2 Runtime, que não pôde ser instalado sozinho.' + #13#10 + #13#10 +
      'Se o Entrelinhas não abrir, instale o WebView2 em https://developer.microsoft.com/microsoft-edge/webview2/ e tente de novo.',
      mbInformation, MB_OK
    );
  end;
end;

procedure EnsureWebView2Runtime();
var
  BootstrapperPath: String;
  ResultCode: Integer;
  InstalledOk: Boolean;
begin
  if IsWebView2Installed() then
    Exit;

  InstalledOk := False;
  Log('Microsoft Edge WebView2 Runtime not detected; downloading Evergreen Bootstrapper...');
  WizardForm.StatusLabel.Caption := 'Instalando o Microsoft Edge WebView2 Runtime...';
  try
    DownloadTemporaryFile('{#WebView2BootstrapperURL}', 'MicrosoftEdgeWebview2Setup.exe', '', nil);
    BootstrapperPath := ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe');
    if FileExists(BootstrapperPath) then
    begin
      if Exec(BootstrapperPath, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
      begin
        if (ResultCode = 0) or IsWebView2Installed() then
          InstalledOk := True
        else
          Log(Format('WebView2 bootstrapper exited with code %d', [ResultCode]));
      end
      else
      begin
        Log(Format('Failed to launch WebView2 bootstrapper (error %d)', [ResultCode]));
      end;
    end;
  except
    Log('Could not download WebView2 Runtime automatically: ' + GetExceptionMessage);
  end;

  if not InstalledOk then
    ShowWebView2ManualHint();
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    EnsureWebView2Runtime();
  end;
end;

function InitializeUninstall(): Boolean;
var
  ResultCode: Integer;
  Waited: Integer;
begin
  Result := True;
  if CheckForMutexes('Local\EntrelinhasSingleInstance') then
  begin
    { Asked to quit first, so a meeting being recorded is closed and kept; killed only if it
      doesn't go within 20 seconds. }
    Exec(ExpandConstant('{app}\{#AppExeName}'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Waited := 0;
    while CheckForMutexes('Local\EntrelinhasSingleInstance') and (Waited < 20000) do
    begin
      Sleep(250);
      Waited := Waited + 250;
    end;
    if CheckForMutexes('Local\EntrelinhasSingleInstance') then
      Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM entrelinhas.exe /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
  { What is left from this folder holds its files: the MCP helpers AI apps start
    ("entrelinhas.exe --mcp") and a local AI server. They keep nothing, so they are ended. }
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "Get-Process entrelinhas,llama-server -ErrorAction SilentlyContinue | Where-Object { $_.Path -like ''' + ExpandConstant('{app}') + '\*'' } | Stop-Process -Force"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
  ModelsDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    { The downloaded models take several GB and can be downloaded again, so the person decides.
      What they recorded and wrote is never deleted here. }
    DataDir := ExpandConstant('{localappdata}\Entrelinhas');
    ModelsDir := DataDir + '\models';
    if (not UninstallSilent()) and DirExists(ModelsDir) then
    begin
      if MsgBox('Apagar também os modelos de fala e de IA que o Entrelinhas baixou? Eles ocupam vários GB e podem ser baixados de novo.' + #13#10#13#10 +
                'Suas reuniões, ditados e anotações não são apagados. Eles continuam em:' + #13#10 + DataDir,
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(ModelsDir, True, True, True);
    end;
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Entrelinhas');
    RegDeleteKeyIncludingSubkeys(HKEY_CURRENT_USER, 'Software\Classes\AppUserModelId\Entrelinhas.Desktop');
  end;
end;
