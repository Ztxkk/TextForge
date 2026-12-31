# Uses the built program like a person would: types, saves, crashes, restores, registers.
#   tools\try-windows.ps1 -Exe target\release\textforge.exe -Out pictures
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -Namespace Native -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
'@
$Exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$work = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
$env:TEXTFORGE_HOME = "$work\home"

function Expect($what, [scriptblock]$check) {
    foreach ($i in 1..300) { if (& $check) { return }; Start-Sleep -Milliseconds 100 }
    Get-Process textforge -ErrorAction SilentlyContinue | Format-Table Id, MainWindowTitle, Path | Out-Host
    Get-Content "$work\home\state\textforge.log" -ErrorAction SilentlyContinue | Out-Host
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
    Start-Sleep 2
    # Windows does not let every program come to the front. A window that is restored may do so.
    $window = $process.MainWindowHandle
    Expect 'the focus' {
        if ([Native.Window]::GetForegroundWindow() -eq $window) { return $true }
        [Native.Window]::ShowWindow($window, 6) | Out-Null
        [Native.Window]::ShowWindow($window, 9) | Out-Null
        (New-Object -ComObject WScript.Shell).AppActivate($process.Id) | Out-Null
        Start-Sleep -Milliseconds 300
        [Native.Window]::GetForegroundWindow() -eq $window
    }
    Start-Sleep -Milliseconds 500
}
function Send($keys) { [Windows.Forms.SendKeys]::SendWait($keys); Start-Sleep -Milliseconds 300 }
function Save-Picture($name) {
    $size = [Windows.Forms.SystemInformation]::VirtualScreen.Size
    $picture = New-Object Drawing.Bitmap $size.Width, $size.Height
    [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $size)
    $picture.Save("$Out\$name.png")
}

$file = "$work\a.txt"
[IO.File]::WriteAllText($file, "first line`r`n")
Open-Window "`"$file`""
Send 'Hello '
Send '^s'
Expect 'saving' { [IO.File]::ReadAllText($file) -eq "Hello first line`r`n" }
Send '^{END}not saved'
Start-Sleep 2
Save-Picture 'windows'

# The process ends without a warning. Nothing may be lost.
$process.Kill(); $process.WaitForExit()
Open-Window
Expect 'the text that was not saved' { Send '^a'; Send '^c'; (Get-Clipboard -Raw) -like '*not saved' }
if ([IO.File]::ReadAllText($file) -like '*not saved*') { throw 'the file was changed without a command' }

# A second start hands its file over to the window that is already open.
Set-Content "$work\b.txt" 'second'
$second = Start-Process $Exe -ArgumentList "`"$work\b.txt`"" -PassThru
if (-not $second.WaitForExit(10000)) { throw 'the second start did not end' }
Expect 'the second file' { $process.Refresh(); $process.MainWindowTitle -eq 'b.txt - TextForge' }
Save-Picture 'windows-restored'
$process.Kill()

Start-Process $Exe -ArgumentList '--register' -Wait
$command = (Get-Item 'HKCU:\Software\Classes\TextForge.Document\shell\open\command').GetValue('')
if ($command -ne "`"$Exe`" `"%1`"") { throw "registered as $command" }
Start-Process $Exe -ArgumentList '--unregister' -Wait
if (Test-Path 'HKCU:\Software\Classes\TextForge.Document') { throw 'still registered' }
Remove-Item -Recurse -Force $work
'everything works'
