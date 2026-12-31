# Uses the built program: types, saves, crashes, restores, registers.
#   tools\try-windows.ps1 -Exe target\release\textforge.exe -Out pictures
# The window does not need the focus. Keys are sent to it directly, and menus are used like a screen reader does.
# Do not type while it runs, the window would get those keys as well.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Native -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern short VkKeyScan(char c);
[DllImport("user32.dll")] public static extern uint MapVirtualKey(uint code, uint type);
'@
$Exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$work = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
New-Item -ItemType Directory "$work\home" | Out-Null
$env:TEXTFORGE_HOME = "$work\home"
Set-Content "$work\home\settings.toml" 'language = "en"'

function Expect($what, [scriptblock]$check) {
    $end = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $end) { if (& $check) { return }; Start-Sleep -Milliseconds 100 }
    Get-Process textforge -ErrorAction SilentlyContinue | Format-Table Id, MainWindowTitle, Path | Out-Host
    "the file: $(Read-File)" | Out-Host
    Get-Content "$work\home\state\textforge.log" -ErrorAction SilentlyContinue | Out-Host
    if ($env:CI) { Save-Picture 'failed' }
    Get-Process textforge -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Stop-Process -Force
    throw "failed: $what"
}
function Open-Window($arguments) {
    $start = @{ FilePath = $Exe }
    if ($arguments) { $start.ArgumentList = $arguments }
    Start-Process @start
    # Without OpenGL the program starts itself again with another renderer, so the process can change.
    Expect 'a window' {
        $script:process = Get-Process textforge -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq $Exe -and $_.MainWindowTitle -like '*TextForge' } | Select-Object -First 1
        $process
    }
    $script:window = $process.MainWindowHandle
    Start-Sleep 1
}
function Send-Text($text) {
    # WM_NCACTIVATE and WM_SETFOCUS: the window reacts to keys as if it was in front.
    [Native.Window]::PostMessage($window, 0x86, 1, 0) | Out-Null
    [Native.Window]::PostMessage($window, 0x07, 0, 0) | Out-Null
    Start-Sleep -Milliseconds 300
    foreach ($c in $text.ToCharArray()) {
        $key = [Native.Window]::VkKeyScan($c) -band 0xff
        $scan = [int64][Native.Window]::MapVirtualKey($key, 0) -shl 16
        [Native.Window]::PostMessage($window, 0x100, $key, $scan -bor 1) | Out-Null
        # Windows makes the character out of the key only when the window reads it. A message that is already
        # waiting behind it would be read first, and the character would be lost. A real keyboard cannot do that.
        Start-Sleep -Milliseconds 300
        [Native.Window]::PostMessage($window, 0x101, $key, $scan -bor 0xC0000001L) | Out-Null
        Start-Sleep -Milliseconds 100
    }
}
function Use-Menu($menu, $item) {
    foreach ($name in $menu, $item) {
        $same = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), $name
        Expect "the menu entry $name" {
            $root = [Windows.Automation.AutomationElement]::FromHandle($window)
            $script:entry = $root.FindFirst([Windows.Automation.TreeScope]::Descendants, $same)
            $entry
        }
        $entry.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
}
function Save-Picture($name) {
    $size = [Windows.Forms.SystemInformation]::VirtualScreen.Size
    $picture = New-Object Drawing.Bitmap $size.Width, $size.Height
    try {
        [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $size)
        $picture.Save("$Out\$name.png")
    } catch { "no picture: $_" }
}

$file = "$work\a.txt"
# While Windows puts the new file in the place of the old one, there is none for a moment.
function Read-File { try { [IO.File]::ReadAllText($file) } catch [IO.IOException] { '' } }
[IO.File]::WriteAllText($file, "first line`r`n")
Open-Window "`"$file`""
Send-Text 'new '
Expect 'the typed text' { $process.Refresh(); $process.MainWindowTitle -eq '*a.txt - TextForge' }
Use-Menu 'File' 'Save'
Expect 'saving' { (Read-File) -eq "new first line`r`n" }
# The first key after a menu has to reach the text.
Use-Menu 'Edit' 'Copy'
Start-Sleep 1
Send-Text 'lost '
Start-Sleep 2
# Pictures show the whole screen, so they are only taken on a build server.
if ($env:CI) { Save-Picture 'windows' }

# The process ends without a warning. Nothing may be lost.
$process.Kill(); $process.WaitForExit()
if ((Read-File) -like '*lost*') { throw 'the file was changed without a command' }
Open-Window
Expect 'the text that was not saved' { $process.Refresh(); $process.MainWindowTitle -eq '*a.txt - TextForge' }
Use-Menu 'File' 'Save'
Expect 'saving the restored text' { (Read-File) -eq "new lost first line`r`n" }

# A second start hands its file over to the window that is already open.
Set-Content "$work\b.txt" 'second'
$second = Start-Process $Exe -ArgumentList "`"$work\b.txt`"" -PassThru
if (-not $second.WaitForExit(10000)) { throw 'the second start did not end' }
Expect 'the second file' { $process.Refresh(); $process.MainWindowTitle -eq 'b.txt - TextForge' }
$process.Kill(); $process.WaitForExit()

# On a build server only, because this changes the entries of the current user.
if ($env:CI) {
    Start-Process $Exe -ArgumentList '--register' -Wait
    $command = (Get-Item 'HKCU:\Software\Classes\TextForge.Document\shell\open\command').GetValue('')
    if ($command -ne "`"$Exe`" `"%1`"") { throw "registered as $command" }
    Start-Process $Exe -ArgumentList '--unregister' -Wait
    if (Test-Path 'HKCU:\Software\Classes\TextForge.Document') { throw 'still registered' }
}
Remove-Item -Recurse -Force $work
'everything works'
