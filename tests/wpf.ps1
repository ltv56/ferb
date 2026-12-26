# A WPF window, which draws all of itself: only UI Automation knows what is where in it.
# Runs `ferb find` on it for each name, parted by |, and says how each ended.
param([string]$wanted)
Add-Type -AssemblyName PresentationFramework
$window = [Windows.Markup.XamlReader]::Parse(@'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" Title="ferb-wpf"
        WindowStyle="None" Left="100" Top="100" Width="300" Height="300">
  <StackPanel>
    <TextBlock Name="long" Height="20"/>
    <ScrollViewer Height="60"><StackPanel Name="list"/></ScrollViewer>
    <Button Content="under" Height="30"/>
    <Button Content="kept away" Height="30" AutomationProperties.IsOffscreenBehavior="Offscreen"/>
  </StackPanel>
</Window>
'@)
# As the name of a box that holds a document is.
$window.FindName('long').Text = 'y' * 500
$list = $window.FindName('list')
foreach ($i in 0..20) {
    $button = New-Object Windows.Controls.Button
    $button.Content = "item $i"
    $button.Height = 30
    $null = $list.Children.Add($button)
}
$script:names = $wanted.Split('|')
$script:at = 0
# A timer, so that the window goes on answering while the tool asks it.
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromMilliseconds(100)
$timer.Add_Tick({
    if ($script:run -and -not $script:run.HasExited) { return }
    if ($script:run) { [Console]::Out.WriteLine("ended $($script:name): $($script:run.ExitCode)") }
    if ($script:at -eq $script:names.Count) { $timer.Stop(); $window.Close(); return }
    $script:name = $script:names[$script:at++]
    [Console]::Out.WriteLine("asked $($script:name)")
    $arguments = 'find', 'ferb-wpf', "`"$($script:name)`"", '500'
    $script:run = Start-Process $env:FERB -NoNewWindow -PassThru -ArgumentList $arguments
    # Without this, the exit code is not kept.
    $null = $script:run.Handle
})
$window.Add_ContentRendered({ $timer.Start() })
$null = $window.ShowDialog()
