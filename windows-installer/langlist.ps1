# langlist.ps1 add|remove — 把森宝输入法加进/移出当前用户的语言列表。
# 26300 预览版的「设置」应用添加键盘不落盘，只能走 Set-WinUserLanguageList；
# MSI 的自定义动作以用户身份运行本脚本（上下文与用户手动执行一致）。
# add 时顺带播种词库版本号（仅当不存在时，与 install.cmd 同口径）。
param([string]$Mode)
$tip = '0804:{705908CB-F2F6-4969-AB44-8FD6B12FABCD}{555A974C-14EE-4CD6-82B4-D7A9BA978792}'
$list = Get-WinUserLanguageList
if ($Mode -eq 'add') {
    if ($list[0].InputMethodTips -notcontains $tip) {
        $list[0].InputMethodTips.Add($tip)
        Set-WinUserLanguageList $list -Force
    }
    if (-not (Test-Path 'HKCU:\Software\SenbaoIME')) {
        New-Item 'HKCU:\Software\SenbaoIME' -Force | Out-Null
    }
    if (-not (Get-ItemProperty 'HKCU:\Software\SenbaoIME' -Name DictVersion -ErrorAction SilentlyContinue)) {
        Set-ItemProperty 'HKCU:\Software\SenbaoIME' -Name DictVersion -Value '202612.1'
    }
} elseif ($Mode -eq 'remove') {
    if ($list[0].InputMethodTips -contains $tip) {
        $list[0].InputMethodTips.Remove($tip)
        Set-WinUserLanguageList $list -Force
    }
}
