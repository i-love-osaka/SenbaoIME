// Senbao MSI script actions (JScript, runs inside msiexec: no console windows).
// killHosts: stop the input hosts and any leftover tray so DLL files are free.
// langAdd/langRemove: run langlist.ps1 via PowerShell with a hidden window.
// cleanupTray: the tray agent was dropped (user decision); kill it if running
// and remove its logon autostart entries (both historical value names).
function terminateByName(name) {
    try {
        var wmi = GetObject("winmgmts:\\\\root\\cimv2");
        var procs = wmi.ExecQuery("SELECT * FROM Win32_Process WHERE Name='" + name + "'");
        var e = new Enumerator(procs);
        for (; !e.atEnd(); e.moveNext()) {
            try { e.item().Terminate(); } catch (err) {}
        }
    } catch (err) {}
}
function killHosts() {
    terminateByName("ctfmon.exe");
    terminateByName("TextInputHost.exe");
    terminateByName("senbao-tray.exe");
}
function runLang(mode) {
    try {
        var ps1 = Session.Property("CustomActionData");
        var sh = new ActiveXObject("WScript.Shell");
        sh.Run("powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"" + ps1 + "\" " + mode, 0, true);
    } catch (err) {}
}
function langAdd() { runLang("add"); }
function langRemove() { runLang("remove"); }
function cleanupTray() {
    terminateByName("senbao-tray.exe");
    var sh = new ActiveXObject("WScript.Shell");
    var key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\";
    try { sh.RegDelete(key + "SenbaoIME"); } catch (err) {}
    try { sh.RegDelete(key + "SenbaoTray"); } catch (err) {}
}
