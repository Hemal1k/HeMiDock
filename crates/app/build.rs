// Embeds the icon, the version info and the manifest into the exe (as `ApplicationIcon` and `app.manifest` of the
// original). The test build is named HeMiDockRs, the production build (feature `production`) HeMiDock.
fn main() {
    println!("cargo:rerun-if-changed=../../assets/HeMiDock.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // the production build replaces HeMiDock and carries its names (the installer names the file HeMiDock.exe)
    let production = std::env::var_os("CARGO_FEATURE_PRODUCTION").is_some();
    let name = if production { "HeMiDock" } else { "HeMiDockRs" };
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/HeMiDock.ico")
        .set("FileDescription", name)
        .set("ProductName", "HeMiDock")
        .set("OriginalFilename", &format!("{name}.exe"))
        .set("CompanyName", "HeMi")
        .set("LegalCopyright", "© Richard Hemala")
        .set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <!-- runs with the rights of the user (single actions ask for administrator rights themselves) -->
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v2">
    <security>
      <requestedPrivileges xmlns="urn:schemas-microsoft-com:asm.v3">
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>"#,
        );
    res.compile().expect("resources");
}
