function Set-PluriMailNsisTemplate {
    param([Parameter(Mandatory)][string]$Template)

    function Replace-TemplatePart([string]$Text, [string]$Pattern, [string]$Replacement) {
        $match = [regex]::new($Pattern)
        if ($match.Matches($Text).Count -ne 1) {
            throw (Paket-Metin "Expected one NSIS template match for $Pattern" "NSIS şablonunda tek eşleşme bekleniyor ($Pattern)." "Se esperaba una sola coincidencia de la plantilla NSIS para $Pattern" "Genau eine NSIS-Vorlagenübereinstimmung für $Pattern erwartet" "Une seule correspondance de modèle NSIS attendue pour $Pattern")
        }
        return $match.Replace($Text, [Text.RegularExpressions.MatchEvaluator]{ $Replacement })
    }

    $languageBlock = @'
!insertmacro MUI_RESERVEFILE_LANGDLL
LangString PluriMailPathInvalid ${LANG_ENGLISH} "Couldn't verify the installation folder."
LangString PluriMailPathInvalid ${LANG_TURKISH} "Kurulum dizini doğrulanamadı."
LangString PluriMailPathInvalid ${LANG_SPANISH} "No se pudo verificar la carpeta de instalación."
LangString PluriMailPathInvalid ${LANG_GERMAN} "Der Installationsordner konnte nicht überprüft werden."
LangString PluriMailPathInvalid ${LANG_FRENCH} "Impossible de vérifier le dossier d’installation."
LangString PluriMailPathConflict ${LANG_ENGLISH} "Choose an installation folder outside your PluriMail mail profile."
LangString PluriMailPathConflict ${LANG_TURKISH} "Kurulum dizini PluriMail posta profilinin dışında olmalı."
LangString PluriMailPathConflict ${LANG_SPANISH} "Elige una carpeta de instalación fuera del perfil de correo de PluriMail."
LangString PluriMailPathConflict ${LANG_GERMAN} "Wählen Sie einen Installationsordner außerhalb Ihres PluriMail-Mailprofils."
LangString PluriMailPathConflict ${LANG_FRENCH} "Choisissez un dossier d’installation en dehors du profil de messagerie PluriMail."
LangString PluriMailDeleteSettings ${LANG_ENGLISH} "Remove installer settings"
LangString PluriMailDeleteSettings ${LANG_TURKISH} "Kurucu ayarlarını sil"
LangString PluriMailDeleteSettings ${LANG_SPANISH} "Eliminar la configuración del instalador"
LangString PluriMailDeleteSettings ${LANG_GERMAN} "Einstellungen des Installationsprogramms entfernen"
LangString PluriMailDeleteSettings ${LANG_FRENCH} "Supprimer les paramètres du programme d’installation"

!macro PluriMailReadLanguage
  ReadRegStr $R0 HKCU "${MUI_LANGDLL_REGISTRY_KEY}" "${MUI_LANGDLL_REGISTRY_VALUENAME}"
!macroend
'@
    $Template = Replace-TemplatePart $Template '(?m)^!insertmacro MUI_RESERVEFILE_LANGDLL(?=\r?$)' $languageBlock

    $installLanguage = @'
  !insertmacro PluriMailReadLanguage
  ${If} $R0 == "${LANG_ENGLISH}"
  ${OrIf} $R0 == "${LANG_TURKISH}"
  ${OrIf} $R0 == "${LANG_SPANISH}"
  ${OrIf} $R0 == "${LANG_GERMAN}"
  ${OrIf} $R0 == "${LANG_FRENCH}"
    StrCpy $LANGUAGE $R0
  ${Else}
    StrCpy $LANGUAGE ${LANG_ENGLISH}
  ${EndIf}
  !if "${DISPLAYLANGUAGESELECTOR}" == "true"
    ${IfNot} ${Silent}
    ${AndIf} $PassiveMode <> 1
    ${AndIf} $UpdateMode <> 1
      ; NSIS updates the language table after .onInit. Select the dialog text from the validated language now.
      ${If} $LANGUAGE == ${LANG_TURKISH}
        StrCpy $R1 "Kurucu dili"
        StrCpy $R2 "Kurucu dilini seçin."
      ${ElseIf} $LANGUAGE == ${LANG_SPANISH}
        StrCpy $R1 "Idioma del instalador"
        StrCpy $R2 "Elige el idioma del instalador."
      ${ElseIf} $LANGUAGE == ${LANG_GERMAN}
        StrCpy $R1 "Sprache des Installationsprogramms"
        StrCpy $R2 "Wählen Sie die Sprache des Installationsprogramms."
      ${ElseIf} $LANGUAGE == ${LANG_FRENCH}
        StrCpy $R1 "Langue du programme d’installation"
        StrCpy $R2 "Choisissez la langue du programme d’installation."
      ${Else}
        StrCpy $R1 "Installer language"
        StrCpy $R2 "Choose the installer language."
      ${EndIf}
      LangDLL::LangDialog "$R1" "$R2" A ${MUI_LANGDLL_LANGUAGES} ""
      Pop $R0
      ${If} $R0 == "cancel"
        Abort
      ${EndIf}
      StrCpy $LANGUAGE $R0
    ${EndIf}
  !endif
'@
    $Template = Replace-TemplatePart $Template '(?m)^  !if "\$\{DISPLAYLANGUAGESELECTOR\}" == "true"\r?\n    !insertmacro MUI_LANGDLL_DISPLAY\r?\n  !endif(?=\r?$)' $installLanguage
    $Template = Replace-TemplatePart $Template '(?m)^Function \.onInstSuccess(?=\r?$)' @'
Function .onInstSuccess
  WriteRegStr HKCU "${MUI_LANGDLL_REGISTRY_KEY}" "${MUI_LANGDLL_REGISTRY_VALUENAME}" $LANGUAGE
'@
    $Template = Replace-TemplatePart $Template '(?m)^  !insertmacro MUI_UNGETLANGUAGE(?=\r?$)' @'
  !insertmacro PluriMailReadLanguage
  ${If} $R0 == "${LANG_ENGLISH}"
  ${OrIf} $R0 == "${LANG_TURKISH}"
  ${OrIf} $R0 == "${LANG_SPANISH}"
  ${OrIf} $R0 == "${LANG_GERMAN}"
  ${OrIf} $R0 == "${LANG_FRENCH}"
    !insertmacro MUI_UNGETLANGUAGE
  ${Else}
    StrCpy $LANGUAGE ${LANG_ENGLISH}
  ${EndIf}
'@
    $Template = Replace-TemplatePart $Template '\$\(\s*deleteAppData\)' '$(PluriMailDeleteSettings)'

    $defaultInstall = 'StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"'
    $programInstall = 'StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"'
    $Template = Replace-TemplatePart $Template ([regex]::Escape($defaultInstall)) $programInstall
    $directoryCheck = @'
!macro PluriMailProtectProfile NAME
  System::Call 'kernel32::GetFullPathNameW(w "$LOCALAPPDATA\${NAME}", i ${NSIS_MAX_STRLEN}, w .R0, p 0) i.R2'
  ${If} $R2 = 0
  ${OrIf} $R2 >= ${NSIS_MAX_STRLEN}
    Goto plurimail_path_invalid
  ${EndIf}
  StrCpy $R0 "$R0\"
  StrLen $R2 $R0
  StrCpy $R3 $R1 $R2
  StrCmp $R3 $R0 plurimail_path_overlap
  StrLen $R2 $R1
  StrCpy $R3 $R0 $R2
  StrCmp $R3 $R1 plurimail_path_overlap
!macroend

Section Install
  ; Compare normalized paths with a trailing component separator in both directions.
  StrCpy $R4 $INSTDIR 4
  ${If} $LOCALAPPDATA == ""
  ${OrIf} $INSTDIR == ""
  ${OrIf} $R4 == "\\?\"
  ${OrIf} $R4 == "\\.\"
    Goto plurimail_path_invalid
  ${EndIf}
  System::Call 'kernel32::GetFullPathNameW(w "$INSTDIR", i ${NSIS_MAX_STRLEN}, w .R1, p 0) i.R3'
  ${If} $R3 = 0
  ${OrIf} $R3 >= ${NSIS_MAX_STRLEN}
    Goto plurimail_path_invalid
  ${EndIf}
  StrCpy $R4 $R1 1 -1
  ${If} $R4 != "\"
    StrCpy $R1 "$R1\"
  ${EndIf}
  !insertmacro PluriMailProtectProfile "PluriMail"
  !insertmacro PluriMailProtectProfile "PluriMail Desktop"
  Goto plurimail_path_checked
  plurimail_path_invalid:
    SetErrorLevel 1
    MessageBox MB_OK|MB_ICONSTOP "$(PluriMailPathInvalid)" /SD IDOK
    Abort
  plurimail_path_overlap:
    SetErrorLevel 1
    MessageBox MB_OK|MB_ICONSTOP "$(PluriMailPathConflict)" /SD IDOK
    Abort
  plurimail_path_checked:
'@
    $Template = Replace-TemplatePart $Template '(?m)^Section Install(?=\r?$)' $directoryCheck
    return Replace-TemplatePart $Template '(?m)^  !ifmacrodef NSIS_HOOK_POSTUNINSTALL(?=\r?$)' @'
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}"
  ${EndIf}
  !ifmacrodef NSIS_HOOK_POSTUNINSTALL
'@
}
