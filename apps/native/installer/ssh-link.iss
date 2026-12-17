; SSH LINK 原生桌面端 Windows 安装包脚本。
;
; 由 CI 调用（见 .github/workflows/release.yml），通过 /D 传入以下变量：
;   MyVersion  版本号，例如 0.4.5
;   MyArch     x64 或 arm64
;   SourceExe  已编译好的 ssh-link-native.exe 绝对路径
;   OutputDir  安装包输出目录

#ifndef MyVersion
  #define MyVersion "0.0.0"
#endif
#ifndef MyArch
  #define MyArch "x64"
#endif
#ifndef SourceExe
  #define SourceExe "ssh-link-native.exe"
#endif
#ifndef OutputDir
  #define OutputDir "dist"
#endif

#if MyArch == "arm64"
  #define ArchAllowed "arm64"
#else
  #define ArchAllowed "x64compatible"
#endif

#define MyAppName "SSH LINK"
#define MyAppPublisher "kesry"
#define MyAppExeName "ssh-link-native.exe"
#define MyAppUrl "https://github.com/kesry/ssh-link"

[Setup]
; 固定 AppId：升级时能正确覆盖安装
AppId={{8C6C2B1E-6F3A-4D2A-9F3E-2A7B5C4D1E60}
AppName={#MyAppName}
AppVersion={#MyVersion}
AppVerName={#MyAppName} {#MyVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppUrl}
AppSupportURL={#MyAppUrl}
DefaultDirName={autopf}\SSH LINK
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=ssh-link-{#MyVersion}-windows-{#MyArch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#ArchAllowed}
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务:"; Flags: unchecked

[Files]
; 只安装原生程序本体（不含任何 webview 运行时）
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#MyAppExeName}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "启动 {#MyAppName}"; Flags: nowait postinstall skipifsilent
