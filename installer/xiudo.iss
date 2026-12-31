; 咻Do · Windows 安装包脚本（Inno Setup 6）
;
; 编译：& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\xiudo.iss
; 产物：dist\咻Do-1.0.0-x64-安装包.exe
;
; 安装内容：
;   C:\Program Files\咻Do\咻Do.exe        主程序（不再弹出控制台黑窗）
;   C:\Program Files\咻Do\pdfium.dll      PDF 渲染库
;   C:\Program Files\咻Do\pdf-file.ico    .pdf 文件图标（程序自身图标仍是安装包那个红色 PDF 图）
;
; 安装完成后：
;   1. 以当前用户身份跑 `咻Do.exe --install-shell`，把右键「打印」动词和用户级文件关联装上
;   2. 写一份机器级默认程序声明（Capabilities），让咻Do 出现在「默认应用」列表里
;   3. 打开系统「默认应用」设置页 —— Windows 的 UserChoice 带哈希校验，程序无法代写，
;      最后那一下「设为默认」必须用户自己点

#define AppName "咻Do"
; 版本号由 tools/bump-version.ps1 跟着提交一起维护；
; CI 里还会用 ISCC /DAppVersion=x.y.z 覆盖，所以这里写成可覆盖的形式
#ifndef AppVersion
  #define AppVersion "1.2.3"
#endif
#define AppPublisher "罗中苑"
#define AppExeName "咻Do.exe"
#define ProgId "Xiudo.Pdf"

[Setup]
AppId={{8B2E5B1E-4C0A-4E2B-9A31-6D2E7C9F41A5}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\咻Do
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=咻Do-{#AppVersion}-x64-安装包
SetupIconFile=..\assets\app.ico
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
; Inno Setup 官方安装包里没有简体中文，这里用社区翻译（kira-96/Inno-Setup-Chinese-Simplified-Translation）
Name: "cn"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务："; Flags: unchecked

[Files]
Source: "..\target\release\rust-pdf-reader.exe"; DestDir: "{app}"; DestName: "{#AppExeName}"; Flags: ignoreversion
Source: "..\pdfium\bin\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\pdf-file.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\卸载 {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
; 用户级关联 + 右键「打印」：必须用当前用户身份跑，否则写进管理员账户的 HKCU 没意义
Filename: "{app}\{#AppExeName}"; Parameters: "--install-shell"; Flags: runascurrentuser runhidden waituntilterminated
Filename: "{app}\{#AppExeName}"; Description: "立即启动 {#AppName}"; Flags: nowait postinstall skipifsilent
Filename: "ms-settings:defaultapps?registeredAppUser={#AppName}"; Description: "把 {#AppName} 设为默认 PDF 阅读器"; Flags: postinstall shellexec nowait skipifsilent runascurrentuser

[UninstallRun]
Filename: "{app}\{#AppExeName}"; Parameters: "--uninstall-shell"; Flags: runascurrentuser runhidden waituntilterminated; RunOnceId: "RemoveShellAssoc"

; 卸载时把程序留下的目录一并清掉：偏好（prefs.txt）、打印队列、安装目录自身的残渣
[UninstallDelete]
Type: filesandordirs; Name: "{userappdata}\rust-pdf-reader"
Type: filesandordirs; Name: "{localappdata}\rust-pdf-reader"
Type: filesandordirs; Name: "{app}"

[Code]
const
  CmdOpen = '\shell\open\command';
  CmdPrint = '\shell\XiudoBatchPrint\command';

procedure TryWriteStr(RootKey: Integer; const SubKey, ValueName, Value: String);
begin
  try
    RegWriteStringValue(RootKey, SubKey, ValueName, Value);
  except
    Log('注册表写入失败（已跳过）：' + SubKey + ' [' + ValueName + '] —— ' + GetExceptionMessage);
  end;
end;

procedure TryWriteMulti(RootKey: Integer; const SubKey, ValueName, Value: String);
begin
  try
    RegWriteMultiStringValue(RootKey, SubKey, ValueName, Value);
  except
    Log('注册表多值写入失败（已跳过）：' + SubKey + ' [' + ValueName + '] —— ' + GetExceptionMessage);
  end;
end;

/// 机器级声明：让咻Do 出现在「设置 → 默认应用」里，并让资源管理器认得出 .pdf 归属
procedure RegisterMachineDefaults();
var
  ExePath: String;
begin
  ExePath := ExpandConstant('{app}\{#AppExeName}');

  // 应用条目：Explorer 的「打开方式」列表靠它
  TryWriteStr(HKLM, 'Software\Classes\Applications\{#AppExeName}', 'FriendlyAppName', '{#AppName}');
  TryWriteMulti(HKLM, 'Software\Classes\Applications\{#AppExeName}', 'SupportedTypes', '.pdf');
  TryWriteStr(HKLM, 'Software\Classes\Applications\{#AppExeName}\DefaultIcon', '', '"' + ExePath + '",0');
  TryWriteStr(HKLM, 'Software\Classes\Applications\{#AppExeName}' + CmdOpen, '', '"' + ExePath + '" "%1"');

  // ProgID：文件图标用 pdf-file.ico，和程序图标区分开
  TryWriteStr(HKLM, 'Software\Classes\{#ProgId}', '', 'PDF 文档');
  TryWriteStr(HKLM, 'Software\Classes\{#ProgId}\DefaultIcon', '', ExpandConstant('{app}\pdf-file.ico'));
  TryWriteStr(HKLM, 'Software\Classes\{#ProgId}' + CmdOpen, '', '"' + ExePath + '" "%1"');

  // .pdf 的候选打开程序（机器级；用户级那份由 --install-shell 写）
  TryWriteStr(HKLM, 'Software\Classes\.pdf\OpenWithProgids', '{#ProgId}', '');

  // 默认应用设置页读的就是这里
  TryWriteStr(HKLM, 'Software\{#ProgId}\Capabilities', 'ApplicationName', '{#AppName}');
  TryWriteStr(HKLM, 'Software\{#ProgId}\Capabilities', 'ApplicationDescription', '{#AppName} · 轻量 PDF 阅读器');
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
    Log('清理应用条目失败：' + GetExceptionMessage);
  end;
  try
    RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\{#ProgId}');
  except
    Log('清理 ProgID 失败：' + GetExceptionMessage);
  end;
  try
    RegDeleteKeyIncludingSubkeys(HKLM, 'Software\{#ProgId}');
  except
    Log('清理 Capabilities 失败：' + GetExceptionMessage);
  end;
  try
    RegDeleteValue(HKLM, 'Software\RegisteredApplications', '{#ProgId}');
  except
  end;
  try
    RegDeleteValue(HKLM, 'Software\Classes\.pdf\OpenWithProgids', '{#ProgId}');
  except
  end;

  // 用户自己设过默认的话，UserChoice 里还留着这个 ProgID；不删会变成一条指向空程序的坏选择
  try
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice', 'ProgId', ChoiceProgId) then
      if CompareText(ChoiceProgId, '{#ProgId}') = 0 then
        RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice');
  except
    Log('清理 UserChoice 失败：' + GetExceptionMessage);
  end;

  Log('已清理机器级关联：' + ExePath);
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
