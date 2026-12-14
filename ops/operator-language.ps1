#Requires -Version 7.0
$OperatorLanguage = switch -Case ($env:PLURIMAIL_LANG) {
    'en' { 'en' }
    'tr' { 'tr' }
    'es' { 'es' }
    'de' { 'de' }
    'fr' { 'fr' }
    'auto' {
        $ui = [Globalization.CultureInfo]::CurrentUICulture.TwoLetterISOLanguageName
        if ($ui -cin @('en', 'tr', 'es', 'de', 'fr')) { $ui } else { 'en' }
    }
    default { 'en' }
}

function Get-OperatorText {
    [CmdletBinding()]
    param(
        [string]$English,
        [string]$Turkish,
        [string]$Spanish,
        [string]$German,
        [string]$French
    )
    if ($PSBoundParameters.Count -ne 5) {
        throw 'Get-OperatorText requires five texts.'
    }
    foreach ($value in $English, $Turkish, $Spanish, $German, $French) {
        if ([string]::IsNullOrEmpty($value)) {
            throw 'Get-OperatorText texts must not be empty.'
        }
    }
    switch ($OperatorLanguage) {
        'tr' { return $Turkish }
        'es' { return $Spanish }
        'de' { return $German }
        'fr' { return $French }
        default { return $English }
    }
}
