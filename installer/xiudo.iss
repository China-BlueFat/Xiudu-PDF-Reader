; 鍜籇O 路 Windows 瀹夎鍖呰剼鏈紙Inno Setup 6锛?;
; 缂栬瘧锛? "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\xiudo.iss
; 浜х墿锛歞ist\鍜籇O-1.0.0-x64-瀹夎鍖?exe
;
; 瀹夎鍐呭锛?;   C:\Program Files\鍜籇O\鍜籇O.exe        涓荤▼搴忥紙涓嶅啀寮瑰嚭鎺у埗鍙伴粦绐楋級
;   C:\Program Files\鍜籇O\pdfium.dll      PDF 娓叉煋搴?;   C:\Program Files\鍜籇O\pdf-file.ico    .pdf 鏂囦欢鍥炬爣锛堢▼搴忚嚜韬浘鏍囦粛鏄畨瑁呭寘閭ｄ釜绾㈣壊 PDF 鍥撅級
;
; 瀹夎瀹屾垚鍚庯細
;   1. 浠ュ綋鍓嶇敤鎴疯韩浠借窇 `鍜籇O.exe --install-shell`锛屾妸鍙抽敭銆屾墦鍗般€嶅姩璇嶅拰鐢ㄦ埛绾ф枃浠跺叧鑱旇涓?;   2. 鍐欎竴浠芥満鍣ㄧ骇榛樿绋嬪簭澹版槑锛圕apabilities锛夛紝璁╁捇DO 鍑虹幇鍦ㄣ€岄粯璁ゅ簲鐢ㄣ€嶅垪琛ㄩ噷
;   3. 鎵撳紑绯荤粺銆岄粯璁ゅ簲鐢ㄣ€嶈缃〉 鈥斺€?Windows 鐨?UserChoice 甯﹀搱甯屾牎楠岋紝绋嬪簭鏃犳硶浠ｅ啓锛?;      鏈€鍚庨偅涓€涓嬨€岃涓洪粯璁ゃ€嶅繀椤荤敤鎴疯嚜宸辩偣

#define AppName "鍜籇O"
; 鐗堟湰鍙风敱 tools/bump-version.ps1 璺熺潃鎻愪氦涓€璧风淮鎶わ紱
; CI 閲岃繕浼氱敤 ISCC /DAppVersion=x.y.z 瑕嗙洊锛屾墍浠ヨ繖閲屽啓鎴愬彲瑕嗙洊鐨勫舰寮?#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#define AppPublisher "缃椾腑鑻?
#define AppExeName "鍜籇O.exe"
#define ProgId "Xiudu.Pdf"

[Setup]
AppId={{8B2E5B1E-4C0A-4E2B-9A31-6D2E7C9F41A5}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\鍜籇O
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=鍜籇O-{#AppVersion}-x64-瀹夎鍖?SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
AllowNoIcons=yes

[Languages]
; Inno Setup 瀹樻柟瀹夎鍖呴噷娌℃湁绠€浣撲腑鏂囷紝杩欓噷鐢ㄧぞ鍖虹炕璇戯紙kira-96/Inno-Setup-Chinese-Simplified-Translation锛?Name: "cn"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "鍒涘缓妗岄潰蹇嵎鏂瑰紡"; GroupDescription: "闄勫姞浠诲姟锛?; Flags: unchecked

[Files]
Source: "..\target\release\rust-pdf-reader.exe"; DestDir: "{app}"; DestName: "{#AppExeName}"; Flags: ignoreversion
Source: "..\pdfium\bin\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\pdf-file.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\鍗歌浇 {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
; 鐢ㄦ埛绾у叧鑱?+ 鍙抽敭銆屾墦鍗般€嶏細蹇呴』鐢ㄥ綋鍓嶇敤鎴疯韩浠借窇锛屽惁鍒欏啓杩涚鐞嗗憳璐︽埛鐨?HKCU 娌℃剰涔?Filename: "{app}\{#AppExeName}"; Parameters: "--install-shell"; Flags: runascurrentuser runhidden waituntilterminated
Filename: "{app}\{#AppExeName}"; Description: "绔嬪嵆鍚姩 {#AppName}"; Flags: nowait postinstall skipifsilent
Filename: "ms-settings:defaultapps?registeredAppUser={#AppName}"; Description: "鎶?{#AppName} 璁句负榛樿 PDF 闃呰鍣?; Flags: postinstall shellexec nowait skipifsilent runascurrentuser

[UninstallRun]
Filename: "{app}\{#AppExeName}"; Parameters: "--uninstall-shell"; Flags: runascurrentuser runhidden waituntilterminated; RunOnceId: "RemoveShellAssoc"

[Code]
const
  CmdOpen = '\shell\open\command';
  CmdPrint = '\shell\XiuduBatchPrint\command';

procedure TryWriteStr(RootKey: Integer; const SubKey, ValueName, Value: String);
begin
  try
    RegWriteStringValue(RootKey, SubKey, ValueName, Value);
  except
    Log('娉ㄥ唽琛ㄥ啓鍏ュけ璐ワ紙宸茶烦杩囷級锛? + SubKey + ' [' + ValueName + '] 鈥斺€?' + GetExceptionMessage);
  end;
end;

procedure TryWriteMulti(RootKey: Integer; const SubKey, ValueName, Value: String);
begin
  try
    RegWriteMultiStringValue(RootKey, SubKey, ValueName, Value);
  except
    Log('娉ㄥ唽琛ㄥ鍊煎啓鍏ュけ璐ワ紙宸茶烦杩囷級锛? + SubKey + ' [' + ValueName + '] 鈥斺€?' + GetExceptionMessage);
  end;
end;

/// 鏈哄櫒绾у０鏄庯細璁╁捇DO 鍑虹幇鍦ㄣ€岃缃?鈫?榛樿搴旂敤銆嶉噷锛屽苟璁╄祫婧愮鐞嗗櫒璁ゅ緱鍑?.pdf 褰掑睘
procedure RegisterMachineDefaults();
var
  ExePath: String;
begin
  ExePath := ExpandConstant('{app}\{#AppExeName}');

  // 搴旂敤鏉＄洰锛欵xplorer 鐨勩€屾墦寮€鏂瑰紡銆嶅垪琛ㄩ潬瀹?  TryWriteStr(HKLM, 'Software\Classes\Applications\{#AppExeName}', 'FriendlyAppName', '{#AppName}');
  TryWriteMulti(HKLM, 'Software\Classes\Applications\{#AppExeName}', 'SupportedTypes', '.pdf');
  TryWriteStr(HKLM, 'Software\Classes\Applications\{#AppExeName}\DefaultIcon', '', '"' + ExePath + '",0');
  TryWriteStr(HKLM, 'Software\Classes\Applications\{#AppExeName}' + CmdOpen, '', '"' + ExePath + '" "%1"');

  // ProgID锛氭枃浠跺浘鏍囩敤 pdf-file.ico锛屽拰绋嬪簭鍥炬爣鍖哄垎寮€
  TryWriteStr(HKLM, 'Software\Classes\{#ProgId}', '', 'PDF 鏂囨。');
  TryWriteStr(HKLM, 'Software\Classes\{#ProgId}\DefaultIcon', '', ExpandConstant('{app}\pdf-file.ico'));
  TryWriteStr(HKLM, 'Software\Classes\{#ProgId}' + CmdOpen, '', '"' + ExePath + '" "%1"');

  // .pdf 鐨勫€欓€夋墦寮€绋嬪簭锛堟満鍣ㄧ骇锛涚敤鎴风骇閭ｄ唤鐢?--install-shell 鍐欙級
  TryWriteStr(HKLM, 'Software\Classes\.pdf\OpenWithProgids', '{#ProgId}', '');

  // 榛樿搴旂敤璁剧疆椤佃鐨勫氨鏄繖閲?  TryWriteStr(HKLM, 'Software\{#ProgId}\Capabilities', 'ApplicationName', '{#AppName}');
  TryWriteStr(HKLM, 'Software\{#ProgId}\Capabilities', 'ApplicationDescription', '{#AppName} 路 杞婚噺 PDF 闃呰鍣?);
  TryWriteStr(HKLM, 'Software\{#ProgId}\Capabilities', 'ApplicationIcon', '"' + ExePath + '",0');
  TryWriteStr(HKLM, 'Software\{#ProgId}\Capabilities\FileAssociations', '.pdf', '{#ProgId}');
  TryWriteStr(HKLM, 'Software\RegisteredApplications', '{#ProgId}', 'Software\{#ProgId}\Capabilities');
end;

procedure UnregisterMachineDefaults();
var
  ExePath: String;
  ChoiceProgId: String;
begin
  ExePath := ExpandConstant('{app}\{#AppExeName}');

  try
    RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\Applications\{#AppExeName}');
  except
    Log('娓呯悊搴旂敤鏉＄洰澶辫触锛? + GetExceptionMessage);
  end;
  try
    RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\{#ProgId}');
  except
    Log('娓呯悊 ProgID 澶辫触锛? + GetExceptionMessage);
  end;
  try
    RegDeleteKeyIncludingSubkeys(HKLM, 'Software\{#ProgId}');
  except
    Log('娓呯悊 Capabilities 澶辫触锛? + GetExceptionMessage);
  end;
  try
    RegDeleteValue(HKLM, 'Software\RegisteredApplications', '{#ProgId}');
  except
  end;
  try
    RegDeleteValue(HKLM, 'Software\Classes\.pdf\OpenWithProgids', '{#ProgId}');
  except
  end;

  // 鐢ㄦ埛鑷繁璁捐繃榛樿鐨勮瘽锛孶serChoice 閲岃繕鐣欑潃杩欎釜 ProgID锛涗笉鍒犱細鍙樻垚涓€鏉℃寚鍚戠┖绋嬪簭鐨勫潖閫夋嫨
  try
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice', 'ProgId', ChoiceProgId) then
      if CompareText(ChoiceProgId, '{#ProgId}') = 0 then
        RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice');
  except
    Log('娓呯悊 UserChoice 澶辫触锛? + GetExceptionMessage);
  end;

  Log('宸叉竻鐞嗘満鍣ㄧ骇鍏宠仈锛? + ExePath);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    RegisterMachineDefaults();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    UnregisterMachineDefaults();
end;
