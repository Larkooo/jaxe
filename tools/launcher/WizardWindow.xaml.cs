using System.Windows;
using System.Windows.Media;
using Microsoft.Win32;
using JaxeLauncher.Services;

namespace JaxeLauncher;

public partial class WizardWindow : Window
{
    private readonly string _rootDir;
    private readonly HardwareReport _hw;
    private bool _runtimeOk;
    private bool _gameOk;

    public string SelectedGameExe { get; private set; } = "";

    public WizardWindow(string rootDir, HardwareReport hw, string currentGameExe)
    {
        InitializeComponent();
        _rootDir = rootDir;
        _hw = hw;

        var rt = ConfigStore.ValidateRuntimeFolder(rootDir);
        _runtimeOk = rt.Ok;
        TxtRuntimeStatus.Text = rt.Ok ? $"OK — {rt.Detail}" : $"{rt.Title}\n{rt.Detail}";
        TxtRuntimeStatus.Foreground = (Brush)FindResource(rt.Ok ? "StatusOk" : "StatusError");

        TxtHwHeadline.Text = hw.BannerHeadline;
        TxtHwDetail.Text = hw.BannerDetail;
        TxtHwHeadline.Foreground = (Brush)FindResource(hw.BannerSeverity switch
        {
            "error" => "StatusError",
            "warn" => "StatusWarn",
            _ => "StatusOk"
        });
        if (!string.IsNullOrEmpty(hw.ExternalLinkUrl))
        {
            BtnExternalFork.Content = hw.ExternalLinkLabel ?? "Open link";
            BtnExternalFork.Visibility = Visibility.Visible;
        }

        TxtGameExe.Text = currentGameExe;
        ValidateGame();
    }

    private void TxtGameExe_TextChanged(object sender, System.Windows.Controls.TextChangedEventArgs e) => ValidateGame();

    private void ValidateGame()
    {
        var res = ConfigStore.ValidateGameExe(TxtGameExe.Text, _rootDir);
        _gameOk = res.Ok;
        TxtGameValidation.Text = res.Ok ? $"OK — {res.Detail}" : $"{res.Title}\n{res.Detail}";
        TxtGameValidation.Foreground = (Brush)FindResource(res.Ok ? "StatusOk" : "StatusError");
        BtnFinish.IsEnabled = _runtimeOk && _gameOk;
    }

    private void BtnBrowse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title = "Select unpacked console title executable",
            Filter = "Executable files (*.exe)|*.exe|All files (*.*)|*.*"
        };
        if (dlg.ShowDialog(this) == true)
            TxtGameExe.Text = dlg.FileName;
    }

    private void BtnExternalFork_Click(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrEmpty(_hw.ExternalLinkUrl))
            ProcessRunner.OpenUrl(_hw.ExternalLinkUrl);
    }

    private void BtnFinish_Click(object sender, RoutedEventArgs e)
    {
        SelectedGameExe = TxtGameExe.Text.Trim();
        ConfigStore.WriteConfigBat(_rootDir, SelectedGameExe);
        DialogResult = true;
        Close();
    }
}
