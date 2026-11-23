# DuskTerm shell integration for PowerShell. Dot-sourced at startup, it never edits user files.
if (-not $global:__DuskTermLoaded) {
    $global:__DuskTermLoaded = $true
    $global:__DuskTermStarted = $false
    $global:__DuskTermOriginalPrompt = $function:prompt

    function global:prompt {
        $success = $?
        $code = $global:LASTEXITCODE
        $out = ''
        if ($global:__DuskTermStarted) {
            $status = if ($success) { 0 } elseif ($null -ne $code -and $code -ne 0) { $code } else { 1 }
            $out += "$([char]27)]133;D;$status$([char]7)"
        }
        $global:__DuskTermStarted = $true
        $location = Get-Location
        if ($location.Provider.Name -eq 'FileSystem') {
            $path = ([System.Uri]$location.ProviderPath).AbsolutePath
            $out += "$([char]27)]7;file://$([System.Net.Dns]::GetHostName())$path$([char]7)"
        }
        $out += "$([char]27)]133;A$([char]7)"
        $text = & $global:__DuskTermOriginalPrompt
        $global:LASTEXITCODE = $code
        return "$out$text$([char]27)]133;B$([char]7)"
    }

    if (Get-Module -Name PSReadLine) {
        Set-PSReadLineKeyHandler -Key Enter -ScriptBlock {
            [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()
            [Console]::Write("$([char]27)]133;C$([char]7)")
        }
    }
}
