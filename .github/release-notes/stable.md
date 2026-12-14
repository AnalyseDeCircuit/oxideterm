<!-- RELEASE_CHANGELOG -->

<!-- RELEASE_DOWNLOADS -->

<details>
<summary>📌 Installation Tips / 安装提示</summary>

### macOS

Downloaded `.dmg` files may be quarantined by Gatekeeper. Run in Terminal:

```bash
xattr -cr ~/Downloads/OxideTerm_*.dmg
# or after install / 或安装后
xattr -cr /Applications/OxideTerm.app
```

### Windows

If SmartScreen warns, click **More info** -> **Run anyway**.

若 SmartScreen 弹出警告，点击 **更多信息** -> **仍要运行**。

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian/Ubuntu
sudo dpkg -i OxideTerm_*_linux_*.deb && sudo apt-get install -f

# Fedora/RHEL-compatible systems
sudo dnf install ./OxideTerm_*_linux_*.rpm
```

</details>

## 🔗 Links

- Documentation: https://oxideterm.app
- OxideTerm Mobile: https://github.com/AnalyseDeCircuit/OxideTerm-mobile
- GitHub Issues: https://github.com/AnalyseDeCircuit/oxideterm/issues
- Changelog: [English](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/.github/release-notes/stable-changelog.md) · [中文](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/.github/release-notes/stable-changelog.zh.md)
