; Copyright (C) 2026 the Kelvaroq contributors.
; SPDX-License-Identifier: GPL-3.0-or-later

#ifndef AppVersion
  #error AppVersion is required (build_installer.py passes it)
#endif

[Setup]
AppId={{15AF9981-CE1E-4BA8-A53F-A7C48E052380}
AppName=Kelvaroq
AppVersion={#AppVersion}
AppVerName=Kelvaroq {#AppVersion}
AppPublisher=Kelvaroq contributors
AppPublisherURL=https://kelvaroq.eu
AppSupportURL=https://kelvaroq.eu
AppUpdatesURL=https://kelvaroq.eu
AppCopyright=Copyright (C) 2026 the Kelvaroq contributors
#define Core Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)
#if Pos("-test.", AppVersion) > 0
  #define NumericVersion Core + "." + Copy(AppVersion, Pos("-test.", AppVersion) + 6, 10)
#else
  #define NumericVersion Core + ".0"
#endif
VersionInfoVersion={#NumericVersion}
VersionInfoCompany=Kelvaroq contributors
VersionInfoProductName=Kelvaroq
VersionInfoDescription=Kelvaroq Setup
DefaultDirName={autopf}\Kelvaroq
DefaultGroupName=Kelvaroq
DisableProgramGroupPage=yes
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
UsePreviousPrivileges=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19044
OutputDir={#OutputDir}
OutputBaseFilename=Kelvaroq-Setup-{#AppVersion}
SetupIconFile={#RepoDir}\assets\launcher\kelvaroq.ico
UninstallDisplayIcon={app}\Kelvaroq.exe
UninstallDisplayName=Kelvaroq
LicenseFile={#SourceDir}\LICENSE.txt
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern
ShowLanguageDialog=auto
LanguageDetectionMethod=uilanguage
CloseApplications=no
RestartApplications=no
SetupLogging=yes
SetupMutex=KelvaroqSetup,Global\KelvaroqSetup
#ifdef Sign
SignTool=kelvaroq
SignedUninstaller=yes
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "ptBR"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

Name: "zhCN"; MessagesFile: "compiler:Default.isl"

[LangOptions]
zhCN.LanguageName=简体中文
zhCN.LanguageID=$0804

[CustomMessages]
en.Runtime=Installing the Microsoft Visual C++ runtime...
fr.Runtime=Installation du runtime Microsoft Visual C++...
de.Runtime=Microsoft Visual C++-Laufzeit wird installiert...
es.Runtime=Instalando el runtime de Microsoft Visual C++...
it.Runtime=Installazione del runtime Microsoft Visual C++...
ptBR.Runtime=Instalando o runtime do Microsoft Visual C++...
ru.Runtime=Установка среды выполнения Microsoft Visual C++...
pl.Runtime=Instalowanie środowiska Microsoft Visual C++…
zhCN.Runtime=正在安装 Microsoft Visual C++ 运行库…
en.RemoveData=Also remove your Kelvaroq settings, saves, shader cache and downloaded updates from this PC?%n%nYour games are never touched. Choose No to keep everything for a later installation.
fr.RemoveData=Supprimer aussi vos réglages, sauvegardes, cache de shaders et mises à jour téléchargées de Kelvaroq sur ce PC ?%n%nVos jeux ne sont jamais touchés. Choisissez Non pour tout garder en vue d'une prochaine installation.
de.RemoveData=Auch Ihre Kelvaroq-Einstellungen, Spielstände, den Shader-Cache und heruntergeladene Updates von diesem PC entfernen?%n%nIhre Spiele werden nie angetastet. Wählen Sie Nein, um alles für eine spätere Installation zu behalten.
es.RemoveData=¿Quitar también de este PC tus ajustes, partidas guardadas, caché de shaders y actualizaciones descargadas de Kelvaroq?%n%nTus juegos nunca se tocan. Elige No para conservarlo todo para una instalación posterior.
it.RemoveData=Rimuovere anche da questo PC impostazioni, salvataggi, cache degli shader e aggiornamenti scaricati di Kelvaroq?%n%nI tuoi giochi non vengono mai toccati. Scegli No per conservare tutto per un'installazione futura.
ptBR.RemoveData=Remover também deste PC suas configurações, saves, cache de shaders e atualizações baixadas do Kelvaroq?%n%nSeus jogos nunca são tocados. Escolha Não para manter tudo para uma instalação futura.
ru.RemoveData=Также удалить с этого ПК ваши настройки Kelvaroq, сохранения, кэш шейдеров и загруженные обновления?%n%nВаши игры никогда не затрагиваются. Выберите «Нет», чтобы сохранить всё для будущей установки.
pl.RemoveData=Usunąć też ustawienia Kelvaroq, zapisy, pamięć shaderów i pobrane aktualizacje?%n%nPliki gier pozostaną bez zmian. Wybierz Nie, aby zachować dane do ponownej instalacji.
zhCN.RemoveData=同时删除 Kelvaroq 设置、存档、着色器缓存和已下载的更新吗？%n%n游戏文件不会被删除。若要保留数据供重新安装时使用，请选“否”。
en.CloseRunning=Kelvaroq is open (%1). Close it and continue uninstalling?
fr.CloseRunning=Kelvaroq est ouvert (%1). Le fermer et continuer la désinstallation ?
de.CloseRunning=Kelvaroq ist geöffnet (%1). Schließen und die Deinstallation fortsetzen?
es.CloseRunning=Kelvaroq está abierto (%1). ¿Cerrarlo y continuar con la desinstalación?
it.CloseRunning=Kelvaroq è aperto (%1). Chiuderlo e continuare la disinstallazione?
ptBR.CloseRunning=O Kelvaroq está aberto (%1). Fechá-lo e continuar a desinstalação?
ru.CloseRunning=Kelvaroq открыт (%1). Закрыть его и продолжить удаление?
pl.CloseRunning=Kelvaroq jest otwarty (%1). Zamknąć go i kontynuować odinstalowywanie?
zhCN.CloseRunning=Kelvaroq 正在运行 (%1)。要关闭并继续卸载吗？
en.CloseRunningInstall=Kelvaroq is open (%1). Close it and continue the installation?
fr.CloseRunningInstall=Kelvaroq est ouvert (%1). Le fermer et continuer l'installation ?
de.CloseRunningInstall=Kelvaroq ist geöffnet (%1). Schließen und die Installation fortsetzen?
es.CloseRunningInstall=Kelvaroq está abierto (%1). ¿Cerrarlo y continuar con la instalación?
it.CloseRunningInstall=Kelvaroq è aperto (%1). Chiuderlo e continuare l'installazione?
ptBR.CloseRunningInstall=O Kelvaroq está aberto (%1). Fechá-lo e continuar a instalação?
ru.CloseRunningInstall=Kelvaroq открыт (%1). Закрыть его и продолжить установку?
pl.CloseRunningInstall=Kelvaroq jest otwarty (%1). Zamknąć go i kontynuować instalację?
zhCN.CloseRunningInstall=Kelvaroq 正在运行 (%1)。要关闭并继续安装吗？
en.LockedFiles=These files could not be removed now; they will be removed at the next restart of Windows:%n%n%1
fr.LockedFiles=Ces fichiers n'ont pas pu être supprimés tout de suite ; ils le seront au prochain redémarrage de Windows :%n%n%1
de.LockedFiles=Diese Dateien konnten nicht sofort entfernt werden; sie werden beim nächsten Neustart von Windows entfernt:%n%n%1
es.LockedFiles=Estos archivos no se han podido eliminar ahora; se eliminarán en el próximo reinicio de Windows:%n%n%1
it.LockedFiles=Non è stato possibile rimuovere subito questi file; verranno rimossi al prossimo riavvio di Windows:%n%n%1
ptBR.LockedFiles=Estes arquivos não puderam ser removidos agora; serão removidos na próxima reinicialização do Windows:%n%n%1
ru.LockedFiles=Эти файлы не удалось удалить сейчас; они будут удалены при следующей перезагрузке Windows:%n%n%1
pl.LockedFiles=Te pliki zostaną usunięte przy ponownym uruchomieniu Windows:%n%n%1
zhCN.LockedFiles=Windows 重启后将删除以下文件：%n%n%1

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
#ifdef PersonalDesktop
Source: "{#SourceDir}\kelvaroq-desktop.exe"; Flags: dontcopy
Source: "{#SourceDir}\kelvaroq_pq.dll"; Flags: dontcopy
Source: "{tmp}\kelvaroq-desktop.exe"; DestDir: "{app}"; Flags: external ignoreversion; AfterInstall: VerifyDesktop
Source: "{#SourceDir}\*"; Excludes: "\kelvaroq-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
#else
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
#endif
Source: "{#Redist}"; DestDir: "{tmp}"; DestName: "vc_redist.x64.exe"; Flags: deleteafterinstall; Check: RuntimeNeeded

[Icons]
Name: "{autoprograms}\Kelvaroq"; Filename: "{app}\Kelvaroq.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Kelvaroq"; Filename: "{app}\Kelvaroq.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{tmp}\vc_redist.x64.exe"; Parameters: "/install /quiet /norestart"; StatusMsg: "{cm:Runtime}"; Flags: waituntilterminated; BeforeInstall: ReportRuntime; Check: RuntimeNeeded and IsAdminInstallMode
Filename: "{tmp}\vc_redist.x64.exe"; Parameters: "/install /quiet /norestart"; StatusMsg: "{cm:Runtime}"; Verb: "runas"; Flags: shellexec waituntilterminated; BeforeInstall: ReportRuntime; Check: RuntimeNeeded and not IsAdminInstallMode
Filename: "{app}\Kelvaroq.exe"; Description: "{cm:LaunchProgram,Kelvaroq}"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\Kelvaroq.exe"; WorkingDir: "{app}"; Flags: nowait runasoriginaluser; Check: Relaunch

[UninstallDelete]
Type: filesandordirs; Name: "{app}\.kelvaroq-*"

[Code]
const
  RuntimeKey = 'SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64';

function RuntimeVersionAtLeast(Root: Integer): Boolean;
var
  Installed, Major, Minor, Bld: Cardinal;
begin
  Result := False;
  if RegQueryDWordValue(Root, RuntimeKey, 'Installed', Installed) and (Installed = 1) and
     RegQueryDWordValue(Root, RuntimeKey, 'Major', Major) and
     RegQueryDWordValue(Root, RuntimeKey, 'Minor', Minor) and
     RegQueryDWordValue(Root, RuntimeKey, 'Bld', Bld) then
    Result := (Major > {#RedistMajor}) or ((Major = {#RedistMajor}) and ((Minor > {#RedistMinor}) or
      ((Minor = {#RedistMinor}) and (Bld >= {#RedistBuild}))));
end;

function RuntimeNeeded: Boolean;
begin
  Result := not (RuntimeVersionAtLeast(HKLM32) or RuntimeVersionAtLeast(HKLM64));
end;

function HasParam(Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Name) = 0 then Result := True;
end;

function ParamValue(Name: String): String;
var
  I: Integer;
begin
  Result := '';
  for I := 1 to ParamCount do
    if CompareText(Copy(ParamStr(I), 1, Length(Name) + 1), Name + '=') = 0 then
    begin
      Result := Copy(ParamStr(I), Length(Name) + 2, MaxInt);
      if (Length(Result) >= 2) and (Result[1] = '"') and (Result[Length(Result)] = '"') then
        Result := Copy(Result, 2, Length(Result) - 2);
    end;
end;

function Relaunch: Boolean;
begin
  Result := WizardSilent and HasParam('/RELAUNCH');
end;

var
  LastPercent: Integer;
  FirstCopy: Boolean;

procedure Report(Phase: String; Done, Total: Integer);
var
  Target: String;
begin
  Target := ParamValue('/PROGRESS');
  if Target = '' then Exit;
  Phase := Phase + ' ' + IntToStr(Done) + ' ' + IntToStr(Total);
  if FirstCopy then Phase := Phase + ' new';
  SaveStringToFile(Target, Phase, False);
end;

function CancelFlagged: Boolean;
var
  Flag: String;
begin
  Flag := ParamValue('/CANCEL');
  Result := (Flag <> '') and FileExists(Flag);
end;

const
  MOVEFILE_DELAY_UNTIL_REBOOT = 4;

function MoveFileExDelete(ExistingFileName: String; NewFileName: Cardinal; Flags: Cardinal): Boolean;
  external 'MoveFileExW@kernel32.dll stdcall';

var
  UninstallList: TArrayOfString;

function KelvaroqProgram(Name: String): Boolean;
begin
  Name := Lowercase(Name);
  Result := (Name = 'kelvaroq.exe') or (Name = 'kelvaroq-desktop.exe') or (Name = 'kelvaroq-cli.exe') or
            (Name = 'kelvaroq-engine.exe') or (Name = 'kelvaroq-watch.exe') or (Name = 'kelvaroq-nvprofile.exe') or
            (Name = 'python.exe') or (Name = 'pythonw.exe');
end;

function RunningFromApp(var Ids: TArrayOfString; var Names: String): Integer;
var
  Locator, Service, Items, Item: Variant;
  I: Integer;
  Folder, Path, Name, Id: String;
begin
  Result := 0;
  Names := '';
  SetArrayLength(Ids, 0);
  Folder := Lowercase(AddBackslash(ExpandConstant('{app}')));
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Items := Service.ExecQuery('SELECT ProcessId, Name, ExecutablePath FROM Win32_Process WHERE ' +
      'Name = ''Kelvaroq.exe'' OR Name = ''kelvaroq-desktop.exe'' OR Name = ''kelvaroq-cli.exe'' OR ' +
      'Name = ''kelvaroq-engine.exe'' OR Name = ''kelvaroq-watch.exe'' OR Name = ''kelvaroq-nvprofile.exe'' OR Name = ''python.exe'' OR Name = ''pythonw.exe''');
    for I := 0 to Items.Count - 1 do
    begin
      Item := Items.ItemIndex(I);
      if VarIsNull(Item.ExecutablePath) then Continue;
      Path := Item.ExecutablePath;
      Name := Item.Name;
      Id := IntToStr(Integer(Item.ProcessId));
      if Copy(Lowercase(Path), 1, Length(Folder)) <> Folder then Continue;
      if not KelvaroqProgram(Name) then Continue;
      SetArrayLength(Ids, Result + 1);
      Ids[Result] := Id;
      Result := Result + 1;
      if Pos(Name, Names) = 0 then
      begin
        if Names <> '' then Names := Names + ', ';
        Names := Names + Name;
      end;
    end;
  except
    Log('Could not list the running programs: ' + GetExceptionMessage);
  end;
end;

#ifdef PersonalDesktop
var
  DesktopHash: String;

function StageDesktop: Boolean;
var
  Image, Claim, Prefix, Suffix: AnsiString;
  Desktop: String;
  I, J, Field, First, Status: Integer;
begin
  Result := False;
  Claim := GetEnv('KELVAROQ_SETUP_MANIFEST');
  if (Length(Claim) < 6746) or (Length(Claim) > 7168) then Exit;
  Prefix := 'KELVAROQ-BUILD-PQ1[';
  Suffix := ']KV-END';
  Desktop := ExpandConstant('{tmp}\kelvaroq-desktop.exe');
  ExtractTemporaryFile('kelvaroq-desktop.exe');
  if HasParam('/VERIFYDELIVERY') and
     (CompareText(GetSHA256OfFile(Desktop), GetEnv('KELVAROQ_PROOF_DESKTOP')) <> 0) then Exit;
  if not LoadStringFromFile(Desktop, Image) then Exit;
  First := Length(Image) - 131071;
  if First < 1 then First := 1;
  Field := 0;
  for I := First to Length(Image) - Length(Prefix) - 7168 - Length(Suffix) + 1 do
  begin
    J := 1;
    while J <= Length(Prefix) do
    begin
      if Image[I + J - 1] <> Prefix[J] then Break;
      J := J + 1;
    end;
    if J > Length(Prefix) then
    begin
      if Field <> 0 then Exit;
      Field := I + Length(Prefix);
    end;
  end;
  if Field = 0 then Exit;
  for J := 1 to Length(Suffix) do
    if Image[Field + 7168 + J - 1] <> Suffix[J] then Exit;
  for J := 0 to 7167 do
    if Ord(Image[Field + J]) <> 32 then Exit;
  for J := 1 to Length(Claim) do Image[Field + J - 1] := Claim[J];
  DesktopHash := GetSHA256OfString(Image);
  if not SaveStringToFile(Desktop, Image, False) then Exit;
  if GetSHA256OfFile(Desktop) <> DesktopHash then Exit;
  ExtractTemporaryFile('kelvaroq_pq.dll');
  if not Exec(Desktop, '--verify-setup "' + ExpandConstant('{srcexe}') + '"',
              ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Status) then Exit;
  Result := (Status = 0) and (GetSHA256OfFile(Desktop) = DesktopHash);
end;

procedure VerifyDesktop;
begin
  if GetSHA256OfFile(ExpandConstant('{app}\kelvaroq-desktop.exe')) <> DesktopHash then
    RaiseException('Desktop verification failed');
end;
#endif
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Ids: TArrayOfString;
  Names: String;
begin
  Result := '';
#ifdef PersonalDesktop
  if HasParam('/VERIFYDELIVERY') then
  begin
    Result := 'Verification only.';
    if StageDesktop then Report('verified', 1, 1)
    else Report('rejected', 0, 1);
    Exit;
  end;
#endif
  if CancelFlagged then
  begin
    Log('Cancelled by the Kelvaroq Setup front-end before the copy.');
    Report('cancelled', 0, 1);
    Result := 'Cancelled.';
    Exit;
  end;
  if RunningFromApp(Ids, Names) <> 0 then
  begin
    Result := FmtMessage(CustomMessage('CloseRunningInstall'), [Names]);
    Exit;
  end;
#ifdef PersonalDesktop
  if not StageDesktop then
  begin
    Result := 'Desktop preparation failed';
    Exit;
  end;
#endif
  if RunningFromApp(Ids, Names) <> 0 then
  begin
    Result := FmtMessage(CustomMessage('CloseRunningInstall'), [Names]);
    Exit;
  end;
  Report('copy', 0, 1);
  if CancelFlagged then
  begin
    Report('cancelled', 0, 1);
    Result := 'Cancelled.';
    Exit;
  end;
  FirstCopy := (ParamValue('/CANCEL') <> '') and not DirExists(ExpandConstant('{app}')) and
     not RegKeyExists(HKA, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{15AF9981-CE1E-4BA8-A53F-A7C48E052380}_is1');
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  Percent: Integer;
begin
  if MaxProgress <= 0 then Exit;
  Percent := (CurProgress * 100) div MaxProgress;
  if Percent = LastPercent then Exit;
  LastPercent := Percent;
  Report('copy', CurProgress, MaxProgress);
end;

procedure ReportRuntime;
begin
  Report('runtime', 0, 1);
end;

procedure ListedFiles(FileName: String; var Names: TArrayOfString);
var
  Lines: TArrayOfString;
  I, N: Integer;
  Name: String;
begin
  SetArrayLength(Names, 0);
  if not LoadStringsFromFile(FileName, Lines) then Exit;
  N := 0;
  SetArrayLength(Names, GetArrayLength(Lines));
  for I := 0 to GetArrayLength(Lines) - 1 do
  begin
    Name := Trim(Lines[I]);
    if (Length(Name) < 3) or (Name[1] <> '"') then Continue;
    if Name[Length(Name)] = ',' then Name := Copy(Name, 1, Length(Name) - 1);
    if (Length(Name) < 3) or (Name[Length(Name)] <> '"') then Continue;
    Name := Copy(Name, 2, Length(Name) - 2);
    if (Pos('..', Name) > 0) or (Pos(':', Name) > 0) or (Pos('\', Name) > 0) or (Name[1] = '/') then Continue;
    StringChangeEx(Name, '/', '\', True);
    Names[N] := Name;
    N := N + 1;
  end;
  SetArrayLength(Names, N);
end;

function Listed(Name: String; Names: TArrayOfString): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 0 to GetArrayLength(Names) - 1 do
    if CompareText(Names[I], Name) = 0 then begin Result := True; Exit; end;
end;

procedure RemoveListedFiles;
var
  Names: TArrayOfString;
  I: Integer;
begin
  ListedFiles(ExpandConstant('{app}\kelvaroq-files.json'), Names);
  for I := 0 to GetArrayLength(Names) - 1 do
    if FileExists(ExpandConstant('{app}\') + Names[I]) then DeleteFile(ExpandConstant('{app}\') + Names[I]);
end;

var
  PreviousFiles: TArrayOfString;

procedure PointUninstallToFrontEnd;
var
  Root: Integer;
  Key, FrontEnd, Scope, Command: String;
begin
  FrontEnd := ExpandConstant('{app}\KelvaroqSetup.exe');
  if not FileExists(FrontEnd) then Exit;
  if IsAdminInstallMode then Root := HKLM64 else Root := HKCU;
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{15AF9981-CE1E-4BA8-A53F-A7C48E052380}_is1';
  if RegValueExists(Root, Key, 'UninstallString') then
  begin
    if IsAdminInstallMode then Scope := 'machine' else Scope := 'user';
    Command := '"' + FrontEnd + '" /uninstall /scope=' + Scope + ' /target="' + ExpandConstant('{app}') + '"';
    RegWriteStringValue(Root, Key, 'UninstallString', Command);
    RegWriteStringValue(Root, Key, 'QuietUninstallString', Command + ' /S');
    RegWriteStringValue(Root, Key, 'DisplayIcon', ExpandConstant('{app}\Kelvaroq.exe'));
    Log('Uninstall entry points to ' + FrontEnd);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Current: TArrayOfString;
  I: Integer;
begin
  if CurStep = ssInstall then
  begin
    Report('copy', 0, 1);
    ListedFiles(ExpandConstant('{app}\kelvaroq-files.json'), PreviousFiles);
  end;
  if CurStep = ssPostInstall then
  begin
    Report('finish', 0, 1);
    ListedFiles(ExpandConstant('{app}\kelvaroq-files.json'), Current);
    if GetArrayLength(Current) > 0 then
      for I := 0 to GetArrayLength(PreviousFiles) - 1 do
        if not Listed(PreviousFiles[I], Current) and FileExists(ExpandConstant('{app}\') + PreviousFiles[I]) then
        begin
          DeleteFile(ExpandConstant('{app}\') + PreviousFiles[I]);
          Log('Removed, no longer part of this release: ' + PreviousFiles[I]);
        end;
  end;
  if CurStep = ssDone then
  begin
    PointUninstallToFrontEnd;
    Report('done', 1, 1);
  end;
end;

procedure RemoveEmptyFolders(Folder: String);
var
  Find: TFindRec;
begin
  if FindFirst(Folder + '\*', Find) then
  begin
    try
      repeat
        if (Find.Name <> '.') and (Find.Name <> '..') and
           ((Find.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0) then
          RemoveEmptyFolders(Folder + '\' + Find.Name);
      until not FindNext(Find);
    finally
      FindClose(Find);
    end;
  end;
  RemoveDir(Folder);
end;

function InitializeUninstall: Boolean;
var
  Ids: TArrayOfString;
  Names: String;
begin
  Result := RunningFromApp(Ids, Names) = 0;
end;

procedure ScheduleLeftovers;
var
  I, Count: Integer;
  App, Path, Shown, ResultFile: String;
  Left, Folders, Script: TStringList;
  Lines: TArrayOfString;
begin
  App := ExpandConstant('{app}');
  Left := TStringList.Create;
  Folders := TStringList.Create;
  Folders.Sorted := True;
  Folders.Duplicates := dupIgnore;
  try
    for I := 0 to GetArrayLength(UninstallList) - 1 do
    begin
      Path := AddBackslash(App) + UninstallList[I];
      StringChangeEx(Path, '/', '\', True);
      if FileExists(Path) and not DeleteFile(Path) then
      begin
        Left.Add(Path);
        Log('not removed: ' + Path);
        Path := ExtractFileDir(Path);
        while (Length(Path) > Length(App)) do
        begin
          Folders.Add(Path);
          Path := ExtractFileDir(Path);
        end;
      end;
    end;
    if Left.Count = 0 then Exit;
    Folders.Add(App);
    Shown := '';
    if IsAdmin then
    begin
      for I := 0 to Left.Count - 1 do
        if not MoveFileExDelete(Left[I], 0, MOVEFILE_DELAY_UNTIL_REBOOT) then
          Log('Could not schedule the removal at the next restart: ' + Left[I]);
      for I := Folders.Count - 1 downto 0 do
        MoveFileExDelete(Folders[I], 0, MOVEFILE_DELAY_UNTIL_REBOOT);
    end else begin
      Script := TStringList.Create;
      try
        Script.Add('@echo off');
        Script.Add('chcp 65001 >nul');
        for I := 0 to Left.Count - 1 do
          Script.Add('del /f /q "' + Left[I] + '" 2>nul');
        for I := Folders.Count - 1 downto 0 do
          if Folders[I] <> App then Script.Add('rmdir "' + Folders[I] + '" 2>nul');
        Script.Add('(goto) 2>nul & del /f /q "%~f0" & rmdir "' + App + '" 2>nul');
        SetArrayLength(Lines, Script.Count);
        for I := 0 to Script.Count - 1 do
          Lines[I] := Script[I];
        Path := AddBackslash(App) + 'kelvaroq-cleanup.cmd';
        SaveStringsToUTF8FileWithoutBOM(Path, Lines, False);
        RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\RunOnce', 'KelvaroqCleanup',
          '"' + ExpandConstant('{cmd}') + '" /c ""' + Path + '""');
      finally
        Script.Free;
      end;
    end;
    for I := 0 to Left.Count - 1 do
      Shown := Shown + Copy(Left[I], Length(App) + 2, MaxInt) + #13#10;
    ResultFile := ParamValue('/UNINSTALLRESULT');
    if ResultFile <> '' then
    begin
      Count := Left.Count + 1;
      SetArrayLength(Lines, Count);
      Lines[0] := 'locked';
      for I := 0 to Left.Count - 1 do
        Lines[I + 1] := Left[I];
      SaveStringsToUTF8File(ResultFile, Lines, False);
    end;
    if not UninstallSilent then
      MsgBox(FmtMessage(CustomMessage('LockedFiles'), [Shown]), mbInformation, MB_OK);
  finally
    Left.Free;
    Folders.Free;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  I: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    Report('uninstall', 0, 1);
    ListedFiles(ExpandConstant('{app}\kelvaroq-files.json'), UninstallList);
    I := GetArrayLength(UninstallList);
    SetArrayLength(UninstallList, I + 1);
    UninstallList[I] := 'kelvaroq-files.json';
    RemoveListedFiles;
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    ScheduleLeftovers;
    RemoveEmptyFolders(ExpandConstant('{app}'));
  end;
  if CurUninstallStep = usDone then
    Report('done', 1, 1);
end;
