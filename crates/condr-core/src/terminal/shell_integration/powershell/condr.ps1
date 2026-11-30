# Condr shell integration for PowerShell on Windows (ADR 0080), loaded by the command Condr
# starts PowerShell with, after the person's profile. It marks each prompt and command for
# the terminal (OSC 133) and sets the cursor's shape; the directory is already reported
# by that command's own prompt hook. PowerShell has no hook before a command runs, but the
# host reads each line through PSReadLine's PSConsoleHostReadLine and runs it as soon as
# that returns. Without PSReadLine a prompt mark would have no command mark, which would
# leave the terminal thinking every program sits at a prompt, so the shell gets nothing.
if ($null -eq $global:__CondrShellIntegration -and
    $ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage' -and
    (Get-Command PSConsoleHostReadLine -CommandType Function -ErrorAction Ignore)) {
    $global:__CondrShellIntegration = @{
        Prompt = $function:prompt
        ReadLine = $function:PSConsoleHostReadLine
        Running = $false
    }
    [Console]::Write("$([char]27)]777;notify;condr://shell;integration$([char]7)")

    function global:prompt {
        # Taken first: every statement resets them.
        $succeeded = $global:?
        $nativeCode = $global:LASTEXITCODE
        Set-StrictMode -Off
        $state = $global:__CondrShellIntegration
        $esc = [char]27
        $bel = [char]7
        if ($state.Running) {
            $state.Running = $false
            $code = 0
            if (-not $succeeded) {
                # A cmdlet's error is the newest in $Error and carries the history id of
                # the line that raised it; otherwise the line failed in a native program.
                $last = Get-History -Count 1
                $cmdletFailed = $global:Error.Count -gt 0 -and $null -ne $last -and
                    $global:Error[0].InvocationInfo.HistoryId -eq $last.Id
                $code = if ($nativeCode -and -not $cmdletFailed) { $nativeCode } else { 1 }
            }
            [Console]::Write("$esc]133;D;$code$bel")
        }
        # Written before the person's prompt runs, so one that writes itself with Write-Host
        # is marked too. P rather than A: A starts a fresh line the console behind ConPTY
        # would not know of, and the two would disagree on where the cursor is.
        [Console]::Write("$esc]133;P;k=i$bel")
        # The person's prompt may show whether the command failed, so it sees $? as it was.
        if (-not $succeeded) { Write-Error 'failed' -ErrorAction Ignore }
        $text = @(& $state.Prompt) -join ' '
        # The cursor is a blinking bar while typing.
        "$text$esc]133;B$bel$esc[5 q"
    }

    function global:PSConsoleHostReadLine {
        # First, so PSReadLine still sees the last command's $?.
        $line = & $global:__CondrShellIntegration.ReadLine
        # An empty line, or one Ctrl+C cancelled, runs nothing.
        if (-not [string]::IsNullOrWhiteSpace($line)) {
            $global:__CondrShellIntegration.Running = $true
            # The command starts with the terminal's default cursor.
            [Console]::Write("$([char]27)]133;C$([char]7)$([char]27)[0 q")
        }
        $line
    }
}
