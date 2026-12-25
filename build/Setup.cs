// AgentSoul 图形/静默安装器（2026-12-02 全面升级）
//
// 载荷格式与 Launcher.cs / tools/make-dist.mjs 完全一致：
//   [本 exe][MAGIC "AGENTSOULPKG01" 14B][u64 zipLen 8B][zip][可选 Authenticode 签名尾表]
//
// 用法：
//   AgentSoul-Setup-<ver>.exe                  双击弹出极简现代 WinForms 安装向导（新/老用户自动识别）
//   AgentSoul-Setup-<ver>.exe /S               静默安装/升级到默认或已探测的老目录（绝不弹窗、不读 stdin）
//   AgentSoul-Setup-<ver>.exe /S /D=C:\path    静默安装到指定目录（兼容 /silent /VERYSILENT /SUPPRESSMSGBOXES /DIR=）
//   AgentSoul-Setup-<ver>.exe /S /RESTART      静默安装/升级完成后自动重启主程序（兼容 --restart）
//   AgentSoul-Setup-<ver>.exe /uninstall       卸载（仅删程序文件，完整保留用户 config.json / data / workspace / SELF.md）
//
// ★ 编译约束 /langversion:5：禁止插值字符串、?.、nameof、表达式体、out var。
// ★ 装到 HKCU 下，不需要管理员权限。

using System;
using System.IO;
using System.Drawing;
using System.Windows.Forms;
using System.Collections.Generic;
using System.IO.Compression;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32;

static class Program
{
    static readonly byte[] MAGIC = Encoding.ASCII.GetBytes("AGENTSOULPKG01");
    const string APP_NAME = "AgentSoul";
    const string APP_VER_FALLBACK = "0.0.0-dev";
    const string UNINST_KEY = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\AgentSoul";

    // ★ Authenticode 签名兼容：按 MAGIC 后 u64 精确读取 zip 字节数，绝不读入文件尾证书表。
    static long PayloadLength = -1;

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool AttachConsole(int dwProcessId);
    const int ATTACH_PARENT_PROCESS = -1;

    public static string AppVer()
    {
        try
        {
            string n = Path.GetFileNameWithoutExtension(Assembly.GetExecutingAssembly().Location);
            int i = n.LastIndexOf('-');
            if (i >= 0 && i + 1 < n.Length)
            {
                string v = n.Substring(i + 1);
                bool ok = v.Length > 0;
                for (int k = 0; k < v.Length; k++)
                {
                    char c = v[k];
                    if (!(c >= '0' && c <= '9') && c != '.') { ok = false; break; }
                }
                if (ok) return v;
            }
        }
        catch { }
        return APP_VER_FALLBACK;
    }

    [STAThread]
    static int Main(string[] args)
    {
        try { return Run(args); }
        catch (Exception e)
        {
            WriteErr("失败：" + e.Message);
            try { WriteErr(e.StackTrace); } catch { }
            return 1;
        }
    }

    static void TryAttachParentConsole()
    {
        try
        {
            if (!Console.IsOutputRedirected && !Console.IsErrorRedirected)
                AttachConsole(ATTACH_PARENT_PROCESS);
        }
        catch { }
    }

    static void WriteOut(string line)
    {
        try { Console.WriteLine(line); } catch { }
    }

    static void WriteErr(string line)
    {
        try { Console.Error.WriteLine(line); } catch { }
    }

    static bool HasFlag(string[] args, string flag)
    {
        for (int i = 0; i < args.Length; i++)
            if (string.Equals(args[i], flag, StringComparison.OrdinalIgnoreCase)) return true;
        return false;
    }

    static string ArgValue(string[] args, string prefix)
    {
        for (int i = 0; i < args.Length; i++)
            if (args[i].StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                return args[i].Substring(prefix.Length).Trim('"');
        return null;
    }

    public static string DefaultDir()
    {
        string lad = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return Path.Combine(Path.Combine(lad, "Programs"), APP_NAME);
    }

    static bool IsSandboxMode()
    {
        string k = Environment.GetEnvironmentVariable("AGENT_SOUL_SETUP_UNINSTALL_KEY");
        string s = Environment.GetEnvironmentVariable("AGENT_SOUL_SETUP_SHORTCUT_ROOT");
        return (!string.IsNullOrEmpty(k) && k.Trim().Length > 0)
            || (!string.IsNullOrEmpty(s) && s.Trim().Length > 0);
    }

    static string ActiveUninstallKey()
    {
        string v = Environment.GetEnvironmentVariable("AGENT_SOUL_SETUP_UNINSTALL_KEY");
        if (!string.IsNullOrEmpty(v))
        {
            string trimmed = v.Trim();
            if (trimmed.Length > 0) return trimmed;
        }
        return UNINST_KEY;
    }

    static void GetShortcutRoots(out string programsDir, out string desktopDir)
    {
        string root = Environment.GetEnvironmentVariable("AGENT_SOUL_SETUP_SHORTCUT_ROOT");
        if (!string.IsNullOrEmpty(root))
        {
            string trimmed = root.Trim();
            if (trimmed.Length > 0)
            {
                programsDir = Path.Combine(trimmed, "Programs");
                desktopDir = Path.Combine(trimmed, "Desktop");
                try { Directory.CreateDirectory(programsDir); } catch { }
                try { Directory.CreateDirectory(desktopDir); } catch { }
                return;
            }
        }
        programsDir = Environment.GetFolderPath(Environment.SpecialFolder.Programs);
        desktopDir = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
    }

    static long FindPayloadStart(string self)
    {
        using (FileStream fs = File.OpenRead(self))
        {
            long len = fs.Length;
            int overlap = MAGIC.Length + 8;
            int chunk = 1 << 20;
            byte[] buf = new byte[chunk + overlap];
            long basePos = 0;
            while (basePos < len)
            {
                fs.Position = basePos;
                int want = (int)Math.Min((long)buf.Length, len - basePos);
                int read = 0;
                while (read < want)
                {
                    int n = fs.Read(buf, read, want - read);
                    if (n <= 0) break;
                    read += n;
                }
                if (read < overlap) break;
                for (int i = 0; i <= read - overlap; i++)
                {
                    bool ok = true;
                    for (int j = 0; j < MAGIC.Length; j++) { if (buf[i + j] != MAGIC[j]) { ok = false; break; } }
                    if (!ok) continue;
                    long zipLen = BitConverter.ToInt64(buf, i + MAGIC.Length);
                    long start = basePos + i + MAGIC.Length + 8;
                    if (zipLen <= 0 || start + zipLen > len) continue;
                    PayloadLength = zipLen;
                    return start;
                }
                if (read < buf.Length) break;
                basePos += read - overlap;
            }
        }
        return -1;
    }

    static int Run(string[] args)
    {
        bool isUninstall = HasFlag(args, "/uninstall") || HasFlag(args, "--uninstall");
        string rollbackVer = ArgValue(args, "/Rollback=");
        if (rollbackVer == null || rollbackVer.Length == 0) rollbackVer = ArgValue(args, "--rollback=");
        bool silent = HasFlag(args, "/S") || HasFlag(args, "/silent")
            || HasFlag(args, "/VERYSILENT") || HasFlag(args, "/verysilent")
            || HasFlag(args, "/SUPPRESSMSGBOXES");
        bool restartAfter = HasFlag(args, "/RESTART") || HasFlag(args, "--restart")
            || HasFlag(args, "/RESTARTAPPLICATIONS");
        string dirArg = ArgValue(args, "/D=");
        if (dirArg == null || dirArg.Length == 0) dirArg = ArgValue(args, "/DIR=");
        bool dirExplicit = dirArg != null && dirArg.Length > 0;
        if (dirExplicit) silent = true;

        if (silent || isUninstall || !string.IsNullOrEmpty(rollbackVer)) TryAttachParentConsole();

        if (!string.IsNullOrEmpty(rollbackVer))
        {
            string rbDir = dirExplicit ? dirArg : FindExistingInstall(DefaultDir());
            if (string.IsNullOrEmpty(rbDir)) rbDir = DefaultDir();
            return RollbackVersion(rbDir, rollbackVer);
        }

        if (isUninstall)
        {
            return Uninstall(silent);
        }

        string self = Assembly.GetExecutingAssembly().Location;
        long payload = FindPayloadStart(self);
        if (payload < 0)
        {
            string msg = "这个安装包里没有检测到安装载荷 —— 可能是下载不完整或文件已损坏。";
            WriteErr(msg);
            if (!silent)
            {
                try
                {
                    Application.EnableVisualStyles();
                    MessageBox.Show(msg, "AgentSoul 安装器", MessageBoxButtons.OK, MessageBoxIcon.Error);
                }
                catch { }
            }
            return 2;
        }

        string dir = dirExplicit ? dirArg : DefaultDir();
        string oldRoot = FindExistingInstall(dirExplicit ? dir : Path.GetDirectoryName(self));
        bool upgrading = oldRoot != null && Directory.Exists(oldRoot);

        if (upgrading && !dirExplicit)
        {
            dir = oldRoot;
        }
        else if (upgrading && dirExplicit && !SamePath(dir, oldRoot))
        {
            WriteOut("注意：这台机器上已有 AgentSoul：" + oldRoot);
            WriteOut("      你指定了另一个目录：" + dir);
            WriteOut("      （两份会各自有 config.json 与 data，互不相干）");
        }

        // 双击（非静默）：默认弹出极简现代 WinForms 安装向导，绝不卡 stdin！
        if (!silent)
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            using (SetupWizardForm wiz = new SetupWizardForm(self, payload, dir, oldRoot, upgrading))
            {
                DialogResult dr = wiz.ShowDialog();
                return (dr == DialogResult.OK || wiz.Succeeded) ? 0 : (wiz.Canceled ? 0 : 1);
            }
        }

        // 静默模式：全程不弹窗、不读 stdin
        WriteOut("正在安装 AgentSoul " + AppVer() + " 到 " + dir + " …");
        InstallResult res = Install(self, payload, dir, upgrading, delegate(int pct, string text)
        {
            WriteOut("  [" + pct + "%] " + text);
        });

        WriteOut("");
        WriteOut("✓ 安装完成（版本 " + res.Version + "）");
        WriteOut("  主程序：" + ResolvePrimaryExe(dir));
        string legacyWebExe = Path.Combine(dir, "AgentSoul.exe");
        if (FileNonEmpty(Path.Combine(dir, "AgentSoulNative.exe")) && FileNonEmpty(legacyWebExe))
            WriteOut("  兼容壳：" + legacyWebExe + "（可选 WebView2 回退）");
        WriteOut("  数据：" + res.DataDir);
        WriteOut("  现有内容：" + DescribeData(res.DataDir));
        WriteOut("  卸载：运行 \"" + Path.Combine(dir, "uninstall.exe") + "\" 或 设置→应用→AgentSoul");
        if (restartAfter)
        {
            string primaryExe = ResolvePrimaryExe(dir);
            if (FileNonEmpty(primaryExe))
            {
                try
                {
                    ProcessStartInfo psi = new ProcessStartInfo(primaryExe);
                    psi.WorkingDirectory = dir;
                    psi.UseShellExecute = false;
                    Process.Start(psi);
                    WriteOut("  已自动重启：" + primaryExe);
                }
                catch (Exception ex)
                {
                    WriteErr("  自动重启失败：" + ex.Message);
                }
            }
        }
        return 0;
    }

    /// 优先返回原生 Rust GPU 主程序 AgentSoulNative.exe；若缺失则自动回退至兼容 WebView2 壳 AgentSoul.exe。
    public static string ResolvePrimaryExe(string dir)
    {
        if (string.IsNullOrEmpty(dir)) return "AgentSoulNative.exe";
        string nativeExe = Path.Combine(dir, "AgentSoulNative.exe");
        if (FileNonEmpty(nativeExe)) return nativeExe;
        return Path.Combine(dir, "AgentSoul.exe");
    }

    public static bool SamePath(string a, string b)
    {
        if (string.IsNullOrEmpty(a) || string.IsNullOrEmpty(b)) return false;
        try
        {
            string pa = Path.GetFullPath(a).TrimEnd(Path.DirectorySeparatorChar);
            string pb = Path.GetFullPath(b).TrimEnd(Path.DirectorySeparatorChar);
            return string.Equals(pa, pb, StringComparison.OrdinalIgnoreCase);
        }
        catch { return false; }
    }

    /// 3 层探测机器上已有的安装根（全部基于磁盘与注册表事实）：
    /// ① 当前/首选目录 → ② HKCU Uninstall 注册表 → ③ 常见默认路径 %LOCALAPPDATA%\Programs\AgentSoul
    public static string FindExistingInstall(string preferredDir)
    {
        if (LooksLikeInstall(preferredDir)) return Path.GetFullPath(preferredDir);

        try
        {
            using (RegistryKey k = Registry.CurrentUser.OpenSubKey(ActiveUninstallKey()))
            {
                if (k != null)
                {
                    string loc = k.GetValue("InstallLocation") as string;
                    if (!string.IsNullOrEmpty(loc) && LooksLikeInstall(loc)) return Path.GetFullPath(loc);
                }
            }
        }
        catch { }

        if (!IsSandboxMode())
        {
            string[] probes = new string[] { DefaultDir() };
            for (int i = 0; i < probes.Length; i++)
                if (LooksLikeInstall(probes[i])) return Path.GetFullPath(probes[i]);
        }

        return null;
    }

    public static bool LooksLikeInstall(string dir)
    {
        if (string.IsNullOrEmpty(dir)) return false;
        try
        {
            if (!Directory.Exists(dir)) return false;
            if (File.Exists(Path.Combine(dir, "AgentSoulNative.exe"))) return true;
            if (File.Exists(Path.Combine(dir, "AgentSoul.exe"))) return true;
            if (File.Exists(Path.Combine(dir, "install-info.txt"))) return true;
            if (File.Exists(Path.Combine(Path.Combine(dir, "app"), "current.txt"))) return true;
            if (Directory.Exists(Path.Combine(dir, "data")) && File.Exists(Path.Combine(dir, "config.json"))) return true;
        }
        catch { }
        return false;
    }

    public static string DescribeData(string dataDir)
    {
        if (string.IsNullOrEmpty(dataDir) || !Directory.Exists(dataDir)) return "（全新数据目录，首次启动自动初始化）";
        StringBuilder sb = new StringBuilder();
        try
        {
            string meta = Path.Combine(dataDir, "meta.sqlite");
            if (File.Exists(meta))
            {
                long mb = new FileInfo(meta).Length / (1024 * 1024);
                sb.Append("meta.sqlite ").Append(mb).Append(" MB");
            }
            string graph = Path.Combine(dataDir, "echo-graph.db");
            if (File.Exists(graph))
            {
                long mb = Math.Max(1, new FileInfo(graph).Length / (1024 * 1024));
                if (sb.Length > 0) sb.Append(" · ");
                sb.Append("echo-graph.db ").Append(mb).Append(" MB");
            }
            string sessions = Path.Combine(dataDir, "sessions");
            if (Directory.Exists(sessions))
            {
                int n = Directory.GetFiles(sessions).Length + Directory.GetDirectories(sessions).Length;
                if (sb.Length > 0) sb.Append(" · ");
                sb.Append("sessions ").Append(n).Append(" 项");
            }
            string secrets = Path.Combine(dataDir, "secrets");
            if (Directory.Exists(secrets))
            {
                int n = Directory.GetFiles(secrets, "*.dpapi").Length;
                if (sb.Length > 0) sb.Append(" · ");
                sb.Append("DPAPI 密钥 ").Append(n).Append(" 条");
            }
        }
        catch (Exception e) { return "（读取摘要异常：" + e.Message + "）"; }
        return sb.Length > 0 ? sb.ToString() : "（已存在 data 目录）";
    }

    public static string FindLegacyData(string dir)
    {
        try
        {
            string own = Path.Combine(dir, "data");
            if (Directory.Exists(own)) return own;
            string info = Path.Combine(dir, "install-info.txt");
            if (File.Exists(info))
            {
                string[] ls = File.ReadAllLines(info);
                for (int i = 0; i < ls.Length; i++)
                {
                    if (ls[i].StartsWith("data=", StringComparison.Ordinal))
                    {
                        string v = ls[i].Substring(5).Trim();
                        if (v.Length > 0 && Directory.Exists(v)) return v;
                    }
                }
            }
        }
        catch { }
        return null;
    }

    static bool IsPathUnder(string filePath, string rootDir)
    {
        if (string.IsNullOrEmpty(filePath) || string.IsNullOrEmpty(rootDir)) return false;
        try
        {
            string f = Path.GetFullPath(filePath);
            string r = Path.GetFullPath(rootDir).TrimEnd(Path.DirectorySeparatorChar) + Path.DirectorySeparatorChar;
            return f.StartsWith(r, StringComparison.OrdinalIgnoreCase);
        }
        catch { return false; }
    }

    /// 精确停止位于 targetDir 目录树下的旧进程（AgentSoul.exe / AgentSoulNative.exe / agent-soul-kernel.exe / runtime\node.exe）。
    /// 先发 CloseMainWindow 等 2 秒，未退出再 Kill，随后在 5 秒确认循环内验证全部 HasExited，最后统一 Dispose 句柄。
    public static int StopTargetProcesses(string targetDir, Action<string> log)
    {
        if (string.IsNullOrEmpty(targetDir) || !Directory.Exists(targetDir)) return 0;
        int selfPid = Process.GetCurrentProcess().Id;
        string runtimeDir = Path.Combine(targetDir, "runtime");
        string[] names = new string[] { "AgentSoul", "AgentSoulNative", "agent-soul-kernel", "always-on-engine", "node" };
        HashSet<int> seenPids = new HashSet<int>();
        List<Process> targets = new List<Process>();

        for (int n = 0; n < names.Length; n++)
        {
            Process[] ps = null;
            try { ps = Process.GetProcessesByName(names[n]); } catch { continue; }
            for (int i = 0; i < ps.Length; i++)
            {
                Process p = ps[i];
                bool keep = false;
                try
                {
                    int pid = p.Id;
                    if (pid != selfPid && seenPids.Add(pid))
                    {
                        string exePath = null;
                        try { exePath = p.MainModule.FileName; } catch { exePath = null; }
                        if (!string.IsNullOrEmpty(exePath))
                        {
                            bool match = false;
                            if (string.Equals(names[n], "node", StringComparison.OrdinalIgnoreCase))
                                match = IsPathUnder(exePath, runtimeDir);
                            else
                                match = IsPathUnder(exePath, targetDir);

                            if (match)
                            {
                                targets.Add(p);
                                keep = true;
                            }
                        }
                    }
                }
                catch { }
                finally
                {
                    if (!keep)
                    {
                        try { p.Dispose(); } catch { }
                    }
                }
            }
        }

        if (targets.Count == 0) return 0;
        if (log != null) log("正在优雅停止旧版本进程（" + targets.Count + " 个）…");

        int stopped = 0;
        try
        {
            // 第一阶段：对有主窗口的进程发 CloseMainWindow
            for (int i = 0; i < targets.Count; i++)
            {
                try
                {
                    if (!targets[i].HasExited && targets[i].MainWindowHandle != IntPtr.Zero)
                        targets[i].CloseMainWindow();
                }
                catch { }
            }

            // 等最多 2 秒让进程优雅退出
            Stopwatch sw = Stopwatch.StartNew();
            while (sw.ElapsedMilliseconds < 2000)
            {
                bool anyAlive = false;
                for (int i = 0; i < targets.Count; i++)
                {
                    try { if (!targets[i].HasExited) { anyAlive = true; break; } } catch { }
                }
                if (!anyAlive) break;
                Thread.Sleep(100);
            }

            // 第二阶段：仍未退出的强制结束（此处绝不提前 Dispose，保留句柄给后续 HasExited 确认）
            for (int i = 0; i < targets.Count; i++)
            {
                Process p = targets[i];
                try
                {
                    if (!p.HasExited)
                    {
                        p.Kill();
                        p.WaitForExit(3000);
                    }
                    stopped++;
                }
                catch { }
            }

            // 第三阶段：最多等待 5 秒确认全部目标子进程真正退出，避免升级覆盖时文件句柄仍被占用
            Stopwatch exitSw = Stopwatch.StartNew();
            bool stillRunning = false;
            while (exitSw.ElapsedMilliseconds < 5000)
            {
                stillRunning = false;
                for (int i = 0; i < targets.Count; i++)
                {
                    try
                    {
                        if (!targets[i].HasExited)
                        {
                            stillRunning = true;
                            break;
                        }
                    }
                    catch { }
                }
                if (!stillRunning) break;
                Thread.Sleep(100);
            }
            if (stillRunning && log != null)
            {
                log("警告：部分旧版本进程在 5 秒确认窗口后仍未完全退出，将继续尝试覆盖并在占用时自动重试…");
            }
        }
        finally
        {
            // 统一在 HasExited 确认循环之后释放所有 Process 句柄
            for (int i = 0; i < targets.Count; i++)
            {
                try { targets[i].Dispose(); } catch { }
            }
        }

        if (stopped > 0) Thread.Sleep(400);   // 等待 Windows 释放 exe / dll 文件句柄
        return stopped;
    }

    static bool IsPreservedUserPath(string normRel)
    {
        if (string.IsNullOrEmpty(normRel)) return false;
        string low = normRel.Replace('\\', '/').TrimStart('/').ToLowerInvariant();
        while (low.StartsWith("./")) low = low.Substring(2);
        if (low == "config.json" || low == "config.local.json" || low == "self.md" || low == "token.txt") return true;
        if (low == "data" || low.StartsWith("data/")) return true;
        if (low == "workspace" || low.StartsWith("workspace/")) return true;
        return false;
    }

    static void TryBackupUserConfigs(string dir, string targetVer)
    {
        try
        {
            string cfgMain = Path.Combine(dir, "config.json");
            string cfgLocal = Path.Combine(dir, "config.local.json");
            if (!File.Exists(cfgMain) && !File.Exists(cfgLocal)) return;
            string ts = DateTime.Now.ToString("yyyyMMdd-HHmmss");
            string bakDir = Path.Combine(Path.Combine(Path.Combine(dir, "data"), "backups"), "pre-setup-" + targetVer + "-" + ts);
            Directory.CreateDirectory(bakDir);
            if (File.Exists(cfgMain)) File.Copy(cfgMain, Path.Combine(bakDir, "config.json"), true);
            if (File.Exists(cfgLocal)) File.Copy(cfgLocal, Path.Combine(bakDir, "config.local.json"), true);
        }
        catch { }
    }

    static void ExtractEntryWithRetry(ZipArchiveEntry entry, string target)
    {
        string parent = Path.GetDirectoryName(target);
        if (parent != null && parent.Length > 0) Directory.CreateDirectory(parent);
        Exception last = null;
        for (int attempt = 0; attempt < 6; attempt++)
        {
            try
            {
                entry.ExtractToFile(target, true);
                return;
            }
            catch (Exception ex)
            {
                last = ex;
                Thread.Sleep(300);
            }
        }
        throw new IOException("无法写入文件（可能仍被占用）：" + target + " — " + (last != null ? last.Message : "unknown"), last);
    }

    static void AtomicWriteText(string filePath, string content)
    {
        string dir = Path.GetDirectoryName(filePath);
        if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
        string tmp = filePath + ".tmp-" + Guid.NewGuid().ToString("N").Substring(0, 8);
        File.WriteAllText(tmp, content, new UTF8Encoding(false));
        if (File.Exists(filePath))
        {
            try
            {
                File.Replace(tmp, filePath, null);
                return;
            }
            catch
            {
                File.Copy(tmp, filePath, true);
                try { File.Delete(tmp); } catch { }
                return;
            }
        }
        File.Move(tmp, filePath);
    }

    static bool FileNonEmpty(string p)
    {
        try { return File.Exists(p) && new FileInfo(p).Length > 0; }
        catch { return false; }
    }

    public class InstallResult
    {
        public string Version;
        public string TargetDir;
        public string DataDir;
        public int ExtractedFiles;
        public int PreservedFiles;
        public int StoppedProcesses;
    }

    public static InstallResult Install(string self, long payloadStart, string dir, bool upgrading, Action<int, string> onProgress)
    {
        Action<int, string> report = delegate(int pct, string msg)
        {
            if (onProgress != null) onProgress(pct, msg);
        };

        Directory.CreateDirectory(dir);

        // ① 升级前精确停止目标目录旧进程（AgentSoul.exe / agent-soul-kernel.exe / runtime\node.exe）
        report(8, "检查并停止目标目录下运行中的旧进程…");
        int stopped = StopTargetProcesses(dir, delegate(string m) { report(12, m); });
        if (stopped > 0) report(16, "已停止 " + stopped + " 个旧进程，文件句柄已释放");

        // ② 记录旧版本指针以便失败回滚（保留旧 app/<prevVer>/ 目录）
        string appDir = Path.Combine(dir, "app");
        string curTxt = Path.Combine(appDir, "current.txt");
        string prevVer = "";
        try { if (File.Exists(curTxt)) prevVer = File.ReadAllText(curTxt, Encoding.UTF8).Trim(); } catch { prevVer = ""; }

        string newVer = AppVer();
        if (upgrading) TryBackupUserConfigs(dir, newVer);
        string payloadTmp = Path.Combine(Path.GetTempPath(), "as-payload-" + Guid.NewGuid().ToString("N").Substring(0, 8) + ".zip");
        int extracted = 0;
        int preserved = 0;
        bool switched = false;

        try
        {
            report(20, "正在提取安装包载荷…");
            using (FileStream src = File.OpenRead(self))
            using (FileStream dst = File.Create(payloadTmp))
            {
                src.Position = payloadStart;
                byte[] buf = new byte[1 << 20];
                long remaining = PayloadLength > 0 ? PayloadLength : (src.Length - payloadStart);
                while (remaining > 0)
                {
                    int n = src.Read(buf, 0, (int)Math.Min((long)buf.Length, remaining));
                    if (n <= 0) break;
                    dst.Write(buf, 0, n);
                    remaining -= n;
                }
            }

            report(28, "正在解包程序文件（绝不覆盖你的配置与数据）…");
            using (ZipArchive zip = ZipFile.OpenRead(payloadTmp))
            {
                // 预读 zip 内的 app/current.txt，确定目标版本号，先不写入磁盘
                foreach (ZipArchiveEntry e in zip.Entries)
                {
                    string norm = e.FullName.Replace('\\', '/');
                    if (string.Equals(norm, "app/current.txt", StringComparison.OrdinalIgnoreCase))
                    {
                        using (StreamReader sr = new StreamReader(e.Open(), Encoding.UTF8))
                        {
                            string v = sr.ReadToEnd().Trim();
                            if (v.Length > 0) newVer = v;
                        }
                        break;
                    }
                }

                int total = Math.Max(1, zip.Entries.Count);
                int idx = 0;
                foreach (ZipArchiveEntry e in zip.Entries)
                {
                    idx++;
                    string norm = e.FullName.Replace('\\', '/');
                    if (string.IsNullOrEmpty(norm)) continue;
                    // app/current.txt 留到校验全部通过后原子切换
                    if (string.Equals(norm, "app/current.txt", StringComparison.OrdinalIgnoreCase)) continue;

                    string rel = norm.Replace('/', Path.DirectorySeparatorChar);
                    string target = Path.Combine(dir, rel);

                    if (norm.EndsWith("/"))
                    {
                        Directory.CreateDirectory(target);
                        continue;
                    }

                    // 零损保护用户资产：config.json / config.local.json / data/ / workspace/ / SELF.md 已存在则绝不覆盖
                    if (IsPreservedUserPath(norm) && File.Exists(target))
                    {
                        preserved++;
                        continue;
                    }

                    ExtractEntryWithRetry(e, target);
                    extracted++;

                    if (idx % 60 == 0 || idx == total)
                    {
                        int pct = 28 + (int)((idx * 56L) / total);
                        report(pct, "正在解包程序文件（" + extracted + " / " + total + "）…");
                    }
                }
            }

            // ③ 校验核心文件完整性后再原子切换 app/current.txt
            report(86, "正在校验核心文件完整性…");
            string verDir = Path.Combine(appDir, newVer);
            string nativeExePath = Path.Combine(dir, "AgentSoulNative.exe");
            string legacyExePath = Path.Combine(dir, "AgentSoul.exe");
            if (!FileNonEmpty(nativeExePath) && !FileNonEmpty(legacyExePath))
                throw new IOException("安装校验失败：主程序缺失或为空 — " + nativeExePath + " / " + legacyExePath);
            if (File.Exists(nativeExePath) && !FileNonEmpty(nativeExePath))
                throw new IOException("安装校验失败：原生主程序文件为空 — " + nativeExePath);
            string[] mustHave = new string[]
            {
                Path.Combine(Path.Combine(dir, "runtime"), "node.exe"),
                Path.Combine(Path.Combine(verDir, "src"), "index.mjs"),
                Path.Combine(Path.Combine(verDir, "src"), "core-entry.mjs")
            };
            for (int i = 0; i < mustHave.Length; i++)
            {
                if (!FileNonEmpty(mustHave[i]))
                    throw new IOException("安装校验失败：关键文件缺失或为空 — " + mustHave[i]);
            }

            report(90, "正在原子切换版本指针 app/current.txt → " + newVer + " …");
            AtomicWriteText(curTxt, newVer + "\n");
            switched = true;
        }
        catch
        {
            // 失败回滚：清理残缺新版本目录，确保 app/current.txt 仍指回旧版本
            try
            {
                if (!switched && !string.IsNullOrEmpty(newVer) && !string.Equals(newVer, prevVer, StringComparison.OrdinalIgnoreCase))
                {
                    string badVerDir = Path.Combine(appDir, newVer);
                    if (Directory.Exists(badVerDir)) SafeDelete(badVerDir);
                }
                if (!string.IsNullOrEmpty(prevVer)) AtomicWriteText(curTxt, prevVer + "\n");
            }
            catch { }
            throw;
        }
        finally
        {
            try { if (File.Exists(payloadTmp)) File.Delete(payloadTmp); } catch { }
        }

        // ④ 卸载器、快捷方式、注册表项与 install-info.txt
        report(93, "正在写入卸载程序、快捷方式与系统注册信息…");
        try { File.Copy(self, Path.Combine(dir, "uninstall.exe"), true); }
        catch (Exception e) { WriteErr("  警告：卸载器没复制成 — " + e.Message); }

        try { MakeShortcuts(dir); }
        catch (Exception e) { WriteErr("  警告：快捷方式没建成 — " + e.Message); }

        try
        {
            using (RegistryKey k = Registry.CurrentUser.CreateSubKey(ActiveUninstallKey()))
            {
                if (k != null)
                {
                    k.SetValue("DisplayName", "AgentSoul " + newVer);
                    k.SetValue("DisplayVersion", newVer);
                    k.SetValue("Publisher", "cyanwell");
                    k.SetValue("InstallLocation", dir);
                    k.SetValue("UninstallString", "\"" + Path.Combine(dir, "uninstall.exe") + "\" /uninstall");
                    k.SetValue("DisplayIcon", ResolvePrimaryExe(dir));
                    k.SetValue("NoModify", 1, RegistryValueKind.DWord);
                    k.SetValue("NoRepair", 1, RegistryValueKind.DWord);
                    long kb = 0;
                    try { kb = DirSize(dir) / 1024; } catch { }
                    if (kb > 0) k.SetValue("EstimatedSize", (int)Math.Min((long)int.MaxValue, kb), RegistryValueKind.DWord);
                }
            }
        }
        catch (Exception e) { WriteErr("  警告：注册表项没写进 — " + e.Message); }

        string dataDir = Path.Combine(dir, "data");
        string legacy = FindLegacyData(dir);
        string activeData = legacy != null ? legacy : dataDir;
        try
        {
            StringBuilder info = new StringBuilder();
            info.AppendLine("install-root=" + dir);
            info.AppendLine("version=" + newVer);
            info.AppendLine("primary-exe=" + Path.GetFileName(ResolvePrimaryExe(dir)));
            info.AppendLine("installed-at=" + DateTime.Now.ToString("yyyy-MM-ddTHH:mm:ss"));
            info.AppendLine("data=" + activeData);
            info.AppendLine("upgraded=" + (upgrading ? "yes" : "no"));
            AtomicWriteText(Path.Combine(dir, "install-info.txt"), info.ToString());
        }
        catch (Exception e) { WriteErr("  警告：install-info.txt 没写成 — " + e.Message); }

        report(100, upgrading
            ? ("升级完成（v" + newVer + " · 已完整保留你的配置与数据）")
            : ("安装完成（v" + newVer + "）"));

        InstallResult res = new InstallResult();
        res.Version = newVer;
        res.TargetDir = dir;
        res.DataDir = activeData;
        res.ExtractedFiles = extracted;
        res.PreservedFiles = preserved;
        res.StoppedProcesses = stopped;
        return res;
    }

    static int Uninstall(bool silent)
    {
        string self = Assembly.GetExecutingAssembly().Location;
        string dir = Path.GetDirectoryName(self);

        if (!silent)
        {
            try
            {
                Application.EnableVisualStyles();
                DialogResult ans = MessageBox.Show(
                    "确定要卸载 AgentSoul 吗？\r\n\r\n安装目录：" + dir
                    + "\r\n\r\n放心：你的 config.json、DPAPI 密钥、data/ 记忆索引、workspace/ 与 SELF.md 会完整保留在原位。",
                    "卸载 AgentSoul",
                    MessageBoxButtons.YesNo,
                    MessageBoxIcon.Question);
                if (ans != DialogResult.Yes) return 0;
            }
            catch { }
        }

        WriteOut("卸载 AgentSoul（目录 " + dir + "）…");
        int stopped = StopTargetProcesses(dir, delegate(string m) { WriteOut("  " + m); });
        WriteOut("  已停止 " + stopped + " 个本目录进程");

        // 卸载只删程序文件，用户 config.json / config.local.json / data / workspace / SELF.md 留在原地
        string[] keep = new string[] { "config.json", "config.local.json", "data", "workspace", "SELF.md" };
        int removed = 0;
        int kept = 0;
        if (Directory.Exists(dir))
        {
            string[] files = Directory.GetFiles(dir, "*", SearchOption.AllDirectories);
            for (int i = 0; i < files.Length; i++)
            {
                bool isKept = false;
                for (int k = 0; k < keep.Length; k++)
                {
                    string keepPath = Path.Combine(dir, keep[k]);
                    if (string.Equals(files[i], keepPath, StringComparison.OrdinalIgnoreCase)
                        || files[i].StartsWith(keepPath + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase))
                    {
                        isKept = true;
                        break;
                    }
                }
                if (isKept) { kept++; continue; }
                try { File.Delete(files[i]); removed++; } catch { }
            }
            try
            {
                if (kept == 0) Directory.Delete(dir, true);
                else
                {
                    string[] subs = Directory.GetDirectories(dir, "*", SearchOption.AllDirectories);
                    Array.Sort(subs);
                    Array.Reverse(subs);
                    for (int i = 0; i < subs.Length; i++)
                    {
                        try { if (Directory.GetFileSystemEntries(subs[i]).Length == 0) Directory.Delete(subs[i]); } catch { }
                    }
                }
            }
            catch { }
        }
        WriteOut("  已删除 " + removed + " 个程序文件");

        // 自删卸载器脚本（重试 20 次）
        try
        {
            string selfPath = Assembly.GetExecutingAssembly().Location;
            string selfDir = Path.GetDirectoryName(selfPath);
            if (File.Exists(selfPath))
            {
                string scriptPath = Path.Combine(Path.GetTempPath(), "as-uninst-" + Guid.NewGuid().ToString("N").Substring(0, 8) + ".cmd");
                StringBuilder sb = new StringBuilder();
                sb.AppendLine("@echo off");
                sb.AppendLine("setlocal");
                sb.AppendLine("set RETRY=0");
                sb.AppendLine(":wait");
                sb.AppendLine("if %RETRY% GEQ 20 goto cleanup");
                sb.AppendLine("ping -n 2 127.0.0.1 >nul");
                sb.AppendLine("if exist \"" + selfPath + "\" del /f /q \"" + selfPath + "\" >nul 2>&1");
                sb.AppendLine("if exist \"" + selfPath + "\" ( set /a RETRY+=1 & goto wait )");
                sb.AppendLine(":cleanup");
                sb.AppendLine("if exist \"" + selfDir + "\" rmdir \"" + selfDir + "\" >nul 2>&1");
                sb.AppendLine("(goto) 2>nul & del /f /q \"%~f0\"");
                File.WriteAllText(scriptPath, sb.ToString(), Encoding.Default);
                ProcessStartInfo psi = new ProcessStartInfo("cmd.exe", "/c \"" + scriptPath + "\"");
                psi.CreateNoWindow = true;
                psi.UseShellExecute = false;
                psi.WindowStyle = ProcessWindowStyle.Hidden;
                Process.Start(psi);
            }
        }
        catch { }

        try
        {
            string programsDir;
            string desktopDir;
            GetShortcutRoots(out programsDir, out desktopDir);
            string sm = Path.Combine(programsDir, APP_NAME);
            if (Directory.Exists(sm)) SafeDelete(sm);
            string dt = Path.Combine(desktopDir, APP_NAME + ".lnk");
            if (File.Exists(dt)) File.Delete(dt);
        }
        catch { }
        try { Registry.CurrentUser.DeleteSubKeyTree(ActiveUninstallKey(), false); } catch { }

        WriteOut("✓ 已卸载");
        if (!silent)
        {
            try
            {
                MessageBox.Show(
                    "AgentSoul 程序文件已卸载完成。\r\n\r\n你的数据与配置（config.json / data / workspace）已完整保留在：\r\n" + dir,
                    "卸载完成",
                    MessageBoxButtons.OK,
                    MessageBoxIcon.Information);
            }
            catch { }
        }
        return 0;
    }

    static int RollbackVersion(string dir, string targetVer)
    {
        string appDir = Path.Combine(dir, "app");
        string verDir = Path.Combine(appDir, targetVer);
        string entry = Path.Combine(Path.Combine(verDir, "src"), "index.mjs");
        if (!FileNonEmpty(entry))
        {
            WriteErr("回滚失败：目标版本不存在或缺少入口文件 — " + entry);
            return 2;
        }
        StopTargetProcesses(dir, delegate(string m) { WriteOut("  " + m); });
        AtomicWriteText(Path.Combine(appDir, "current.txt"), targetVer + "\n");
        WriteOut("✓ 已原子回滚 app/current.txt -> " + targetVer);
        return 0;
    }

    static void MakeShortcuts(string dir)
    {
        string programsDir;
        string desktopDir;
        GetShortcutRoots(out programsDir, out desktopDir);
        string primaryExe = ResolvePrimaryExe(dir);
        string legacyExe = Path.Combine(dir, "AgentSoul.exe");
        bool hasLegacyFallback = FileNonEmpty(legacyExe) && !SamePath(primaryExe, legacyExe);
        string legacyCmd = hasLegacyFallback
            ? ("$pl = '" + legacyExe.Replace("'", "''") + "'; " +
               "$sl = $ws.CreateShortcut((Join-Path $d1 'AgentSoul (WebView2 兼容版).lnk')); " +
               "$sl.TargetPath = $pl; $sl.WorkingDirectory = $wd; $sl.IconLocation = ($pl + ',0'); $sl.Save(); ")
            : "";
        string ps =
            "$ws = New-Object -ComObject WScript.Shell; " +
            "$p1 = '" + primaryExe.Replace("'", "''") + "'; " +
            "$wd = '" + dir.Replace("'", "''") + "'; " +
            "$sm = '" + programsDir.Replace("'", "''") + "'; " +
            "$d1 = Join-Path $sm 'AgentSoul'; " +
            "New-Item -ItemType Directory -Force -Path $d1 | Out-Null; " +
            "$oldNative = Join-Path $d1 'AgentSoul Native (Rust).lnk'; if (Test-Path -LiteralPath $oldNative) { Remove-Item -LiteralPath $oldNative -Force -ErrorAction SilentlyContinue }; " +
            "$s = $ws.CreateShortcut((Join-Path $d1 'AgentSoul.lnk')); $s.TargetPath = $p1; $s.WorkingDirectory = $wd; $s.IconLocation = ($p1 + ',0'); $s.Save(); " +
            legacyCmd +
            "$dt = '" + desktopDir.Replace("'", "''") + "'; " +
            "New-Item -ItemType Directory -Force -Path $dt | Out-Null; " +
            "$s2 = $ws.CreateShortcut((Join-Path $dt 'AgentSoul.lnk')); $s2.TargetPath = $p1; $s2.WorkingDirectory = $wd; $s2.IconLocation = ($p1 + ',0'); $s2.Save();";
        ProcessStartInfo psi = new ProcessStartInfo("powershell", "-NoProfile -ExecutionPolicy Bypass -Command \"" + ps + "\"");
        psi.CreateNoWindow = true;
        psi.UseShellExecute = false;
        psi.WindowStyle = ProcessWindowStyle.Hidden;
        Process p = Process.Start(psi);
        p.WaitForExit(20000);
    }

    static void SafeDelete(string d)
    {
        try { Directory.Delete(d, true); }
        catch
        {
            string[] fs = Directory.GetFiles(d, "*", SearchOption.AllDirectories);
            for (int i = 0; i < fs.Length; i++) { try { FileInfo fi = new FileInfo(fs[i]); fi.IsReadOnly = false; fi.Delete(); } catch { } }
            try { Directory.Delete(d, true); } catch { }
        }
    }

    static long DirSize(string d)
    {
        long s = 0;
        string[] files = Directory.GetFiles(d, "*", SearchOption.AllDirectories);
        for (int i = 0; i < files.Length; i++) { try { s += new FileInfo(files[i]).Length; } catch { } }
        return s;
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// 极简现代暗色墨曜风格 WinForms 安装向导（双击默认展示，无黑框）
// ═══════════════════════════════════════════════════════════════════════════
class SetupWizardForm : Form
{
    readonly string _selfPath;
    readonly long _payloadStart;
    readonly string _detectedOldRoot;
    bool _upgrading;
    bool _installing;
    bool _finished;
    string _installedDir;

    public bool Succeeded { get; private set; }
    public bool Canceled { get; private set; }

    Label _lblBadge;
    Label _lblDesc;
    Label _lblDataInfo;
    TextBox _txtDir;
    Button _btnBrowse;
    ProgressBar _bar;
    Label _lblStatus;
    CheckBox _chkLaunch;
    Button _btnPrimary;
    Button _btnCancel;

    public SetupWizardForm(string selfPath, long payloadStart, string initialDir, string detectedOldRoot, bool upgrading)
    {
        _selfPath = selfPath;
        _payloadStart = payloadStart;
        _detectedOldRoot = detectedOldRoot;
        _upgrading = upgrading;
        _installedDir = initialDir;

        Text = "AgentSoul " + Program.AppVer() + " 安装向导";
        ClientSize = new Size(600, 448);
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = true;
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = Color.FromArgb(14, 17, 23);
        ForeColor = Color.FromArgb(230, 237, 243);
        Font = new Font("Microsoft YaHei", 9.5F);
        try { Icon = Icon.ExtractAssociatedIcon(selfPath); } catch { }

        BuildUi(initialDir);
        RefreshModeUi();
    }

    void BuildUi(string initialDir)
    {
        // 顶部标题区
        Label lblTitle = new Label();
        lblTitle.Text = "AgentSoul v" + Program.AppVer();
        lblTitle.Font = new Font("Microsoft YaHei", 18F, FontStyle.Bold);
        lblTitle.ForeColor = Color.FromArgb(244, 246, 250);
        lblTitle.Location = new Point(28, 22);
        lblTitle.AutoSize = true;
        Controls.Add(lblTitle);

        _lblBadge = new Label();
        _lblBadge.Location = new Point(28, 60);
        _lblBadge.Size = new Size(544, 24);
        _lblBadge.Font = new Font("Microsoft YaHei", 9.5F, FontStyle.Bold);
        Controls.Add(_lblBadge);

        // 说明卡片
        Panel card = new Panel();
        card.Location = new Point(28, 94);
        card.Size = new Size(544, 114);
        card.BackColor = Color.FromArgb(22, 27, 34);
        card.BorderStyle = BorderStyle.FixedSingle;

        _lblDesc = new Label();
        _lblDesc.Location = new Point(16, 14);
        _lblDesc.Size = new Size(510, 56);
        _lblDesc.ForeColor = Color.FromArgb(212, 220, 230);
        _lblDesc.Font = new Font("Microsoft YaHei", 9.5F);
        card.Controls.Add(_lblDesc);

        _lblDataInfo = new Label();
        _lblDataInfo.Location = new Point(16, 74);
        _lblDataInfo.Size = new Size(510, 28);
        _lblDataInfo.ForeColor = Color.FromArgb(142, 158, 176);
        _lblDataInfo.Font = new Font("Microsoft YaHei", 8.8F);
        card.Controls.Add(_lblDataInfo);

        Controls.Add(card);

        // 安装目录选择区
        Label lblDirCap = new Label();
        lblDirCap.Text = "安装目录";
        lblDirCap.Location = new Point(28, 224);
        lblDirCap.AutoSize = true;
        lblDirCap.ForeColor = Color.FromArgb(168, 178, 192);
        Controls.Add(lblDirCap);

        _txtDir = new TextBox();
        _txtDir.Location = new Point(28, 250);
        _txtDir.Size = new Size(432, 28);
        _txtDir.BackColor = Color.FromArgb(22, 27, 34);
        _txtDir.ForeColor = Color.FromArgb(230, 237, 243);
        _txtDir.BorderStyle = BorderStyle.FixedSingle;
        _txtDir.Font = new Font("Consolas", 9.5F);
        _txtDir.Text = initialDir;
        _txtDir.TextChanged += new EventHandler(OnDirChanged);
        Controls.Add(_txtDir);

        _btnBrowse = new Button();
        _btnBrowse.Text = "浏览…";
        _btnBrowse.Location = new Point(470, 249);
        _btnBrowse.Size = new Size(102, 28);
        _btnBrowse.FlatStyle = FlatStyle.Flat;
        _btnBrowse.FlatAppearance.BorderColor = Color.FromArgb(56, 66, 80);
        _btnBrowse.BackColor = Color.FromArgb(30, 36, 46);
        _btnBrowse.ForeColor = Color.FromArgb(220, 228, 238);
        _btnBrowse.Click += new EventHandler(OnBrowseClick);
        Controls.Add(_btnBrowse);

        // 实时进度条 + 状态行
        _bar = new ProgressBar();
        _bar.Location = new Point(28, 298);
        _bar.Size = new Size(544, 18);
        _bar.Minimum = 0;
        _bar.Maximum = 100;
        _bar.Value = 0;
        _bar.Style = ProgressBarStyle.Continuous;
        Controls.Add(_bar);

        _lblStatus = new Label();
        _lblStatus.Location = new Point(28, 324);
        _lblStatus.Size = new Size(544, 38);
        _lblStatus.ForeColor = Color.FromArgb(156, 170, 186);
        _lblStatus.Font = new Font("Microsoft YaHei", 9F);
        _lblStatus.Text = "准备就绪。点击下方按钮开始。";
        Controls.Add(_lblStatus);

        // 底部控制栏
        _chkLaunch = new CheckBox();
        _chkLaunch.Text = "安装完成后启动 AgentSoul";
        _chkLaunch.Checked = true;
        _chkLaunch.AutoSize = true;
        _chkLaunch.Location = new Point(28, 392);
        _chkLaunch.ForeColor = Color.FromArgb(210, 220, 232);
        Controls.Add(_chkLaunch);

        _btnCancel = new Button();
        _btnCancel.Text = "取消";
        _btnCancel.Location = new Point(358, 384);
        _btnCancel.Size = new Size(96, 36);
        _btnCancel.FlatStyle = FlatStyle.Flat;
        _btnCancel.FlatAppearance.BorderColor = Color.FromArgb(56, 66, 80);
        _btnCancel.BackColor = Color.FromArgb(28, 33, 42);
        _btnCancel.ForeColor = Color.FromArgb(198, 208, 220);
        _btnCancel.Click += new EventHandler(OnCancelClick);
        Controls.Add(_btnCancel);

        _btnPrimary = new Button();
        _btnPrimary.Location = new Point(464, 384);
        _btnPrimary.Size = new Size(108, 36);
        _btnPrimary.FlatStyle = FlatStyle.Flat;
        _btnPrimary.FlatAppearance.BorderSize = 0;
        _btnPrimary.ForeColor = Color.White;
        _btnPrimary.Font = new Font("Microsoft YaHei", 9.5F, FontStyle.Bold);
        _btnPrimary.Click += new EventHandler(OnPrimaryClick);
        Controls.Add(_btnPrimary);

        FormClosing += new FormClosingEventHandler(OnWizardClosing);
    }

    void RefreshModeUi()
    {
        string target = _txtDir.Text.Trim();
        bool isOld = Program.LooksLikeInstall(target);
        _upgrading = isOld;

        if (_upgrading)
        {
            _lblBadge.Text = "● 检测到已安装版本 · 无损原地升级模式";
            _lblBadge.ForeColor = Color.FromArgb(88, 214, 141);
            _lblDesc.Text = "检测到已有 AgentSoul 安装。将自动停止旧进程并无损原地升级：\r\n完整保留你的 config.json、DPAPI 密钥、data/ 记忆索引、workspace/ 与 SELF.md。";
            string dataDir = Program.FindLegacyData(target);
            if (dataDir == null) dataDir = Path.Combine(target, "data");
            _lblDataInfo.Text = "现有数据：" + Program.DescribeData(dataDir);
            _txtDir.ReadOnly = (_detectedOldRoot != null && Program.SamePath(target, _detectedOldRoot));
            _btnBrowse.Text = _txtDir.ReadOnly ? "更改目录…" : "浏览…";
            _btnPrimary.Text = "立即升级";
            _btnPrimary.BackColor = Color.FromArgb(35, 134, 54);
        }
        else
        {
            _lblBadge.Text = "● 全新干净安装模式 · 无需管理员权限";
            _lblBadge.ForeColor = Color.FromArgb(100, 172, 255);
            _lblDesc.Text = "未检测到旧版本，将干净安装到所选目录（无需管理员权限）。\r\n包含 AgentSoul v4 原生 Rust GPU 桌面主程序、内置向量模型、Rust 内核与兼容回退壳。";
            _lblDataInfo.Text = "所有配置与记忆数据独立存放在安装目录内，卸载时默认保留用户数据。";
            _txtDir.ReadOnly = false;
            _btnBrowse.Text = "浏览…";
            _btnPrimary.Text = "立即安装";
            _btnPrimary.BackColor = Color.FromArgb(47, 129, 247);
        }
    }

    void OnDirChanged(object sender, EventArgs e)
    {
        if (_installing || _finished) return;
        RefreshModeUi();
    }

    void OnBrowseClick(object sender, EventArgs e)
    {
        if (_installing || _finished) return;
        using (FolderBrowserDialog fbd = new FolderBrowserDialog())
        {
            fbd.Description = "选择 AgentSoul 安装目录";
            fbd.ShowNewFolderButton = true;
            if (Directory.Exists(_txtDir.Text.Trim())) fbd.SelectedPath = _txtDir.Text.Trim();
            if (fbd.ShowDialog(this) == DialogResult.OK && !string.IsNullOrEmpty(fbd.SelectedPath))
            {
                _txtDir.ReadOnly = false;
                _txtDir.Text = fbd.SelectedPath;
                RefreshModeUi();
            }
        }
    }

    void OnCancelClick(object sender, EventArgs e)
    {
        if (_installing) return;
        Canceled = true;
        DialogResult = DialogResult.Cancel;
        Close();
    }

    void OnWizardClosing(object sender, FormClosingEventArgs e)
    {
        if (_installing)
        {
            e.Cancel = true;
            return;
        }
        if (!_finished) Canceled = true;
    }

    void OnPrimaryClick(object sender, EventArgs e)
    {
        if (_finished)
        {
            if (_chkLaunch.Checked) LaunchInstalledApp();
            DialogResult = DialogResult.OK;
            Close();
            return;
        }
        if (_installing) return;

        string dir = _txtDir.Text.Trim();
        if (string.IsNullOrEmpty(dir))
        {
            MessageBox.Show(this, "请先选择有效的安装目录。", "AgentSoul 安装向导", MessageBoxButtons.OK, MessageBoxIcon.Warning);
            return;
        }

        _installedDir = dir;
        _installing = true;
        _txtDir.ReadOnly = true;
        _btnBrowse.Enabled = false;
        _btnCancel.Enabled = false;
        _btnPrimary.Enabled = false;
        _bar.Value = 2;
        _lblStatus.ForeColor = Color.FromArgb(148, 198, 255);
        _lblStatus.Text = _upgrading ? "正在准备无损升级…" : "正在准备安装…";

        bool isUpgrade = _upgrading;
        Thread worker = new Thread(delegate()
        {
            try
            {
                Program.InstallResult res = Program.Install(_selfPath, _payloadStart, dir, isUpgrade, delegate(int pct, string msg)
                {
                    SetProgress(pct, msg);
                });
                BeginInvoke(new MethodInvoker(delegate()
                {
                    _installing = false;
                    _finished = true;
                    Succeeded = true;
                    _bar.Value = 100;
                    _lblStatus.ForeColor = Color.FromArgb(88, 214, 141);
                    _lblStatus.Text = (isUpgrade ? "✓ 原地升级完成！" : "✓ 安装完成！")
                        + "（解包 " + res.ExtractedFiles + " 个文件"
                        + (res.PreservedFiles > 0 ? "，已完整保留 " + res.PreservedFiles + " 项用户资产" : "")
                        + "）";
                    _btnPrimary.Text = _chkLaunch.Checked ? "完成并启动" : "完成";
                    _btnPrimary.BackColor = Color.FromArgb(35, 134, 54);
                    _btnPrimary.Enabled = true;
                    _btnCancel.Text = "关闭";
                    _btnCancel.Enabled = true;
                }));
            }
            catch (Exception ex)
            {
                BeginInvoke(new MethodInvoker(delegate()
                {
                    _installing = false;
                    _bar.Value = 0;
                    _lblStatus.ForeColor = Color.FromArgb(255, 128, 118);
                    _lblStatus.Text = "✗ 安装失败：" + ex.Message;
                    _btnBrowse.Enabled = true;
                    _btnCancel.Enabled = true;
                    _btnPrimary.Enabled = true;
                    MessageBox.Show(this,
                        "安装过程中出错（旧版本与你的数据已完整保留，未受破坏）：\r\n\r\n" + ex.Message,
                        "安装失败",
                        MessageBoxButtons.OK,
                        MessageBoxIcon.Error);
                }));
            }
        });
        worker.IsBackground = true;
        worker.Start();
    }

    void SetProgress(int pct, string msg)
    {
        try
        {
            if (IsDisposed) return;
            BeginInvoke(new MethodInvoker(delegate()
            {
                try
                {
                    int v = pct < 0 ? 0 : (pct > 100 ? 100 : pct);
                    _bar.Value = v;
                    _lblStatus.Text = msg;
                }
                catch { }
            }));
        }
        catch { }
    }

    void LaunchInstalledApp()
    {
        try
        {
            string exe = Program.ResolvePrimaryExe(_installedDir);
            if (!File.Exists(exe)) exe = Path.Combine(_installedDir, "AgentSoul.exe");
            if (File.Exists(exe))
            {
                ProcessStartInfo psi = new ProcessStartInfo(exe);
                psi.WorkingDirectory = _installedDir;
                psi.UseShellExecute = true;
                Process.Start(psi);
            }
        }
        catch { }
    }
}
