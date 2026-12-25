; Дополнения к установщику, который создаёт Tauri.

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    ; Вместе с данными пропали бы оригиналы файлов игр, где стоит перевод.
    ; Код 0 значит, что таких игр нет. Любой другой ответ, и данные остаются.
    ClearErrors
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --has-translated-games "$LOCALAPPDATA\${BUNDLEID}"' $R9
    ${If} ${Errors}
      StrCpy $R9 1
    ${EndIf}
    RMDir /r "$INSTDIR\models"
    ${If} $R9 <> 0
      StrCpy $DeleteAppDataCheckboxState 0
      RMDir /r "$LOCALAPPDATA\${BUNDLEID}\models"
      MessageBox MB_OK|MB_ICONINFORMATION "Модели удалены, а библиотека и копии оригиналов оставлены: в ваших играх ещё стоят переводы.$\n$\nЧтобы вернуть играм оригинал, установите LDRUGT снова и нажмите в библиотеке «Вернуть оригинал»." /SD IDOK
    ${EndIf}
  ${EndIf}
  ; Следы обновлений: без этого папка программы осталась бы на диске.
  Delete "$INSTDIR\${MAINBINARYNAME}.exe.old"
  Delete "$INSTDIR\${MAINBINARYNAME}.exe.new"
!macroend
