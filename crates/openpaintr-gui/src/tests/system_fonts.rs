//! The Text tool's family list follows the installed fonts: a chosen family that
//! is gone is reported once and stays chosen, and is used again when it returns.

use openpaintr_engine::installed_fonts::discover;

use super::*;

const JAPANESE: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-Regular.ttf");

#[test]
fn a_missing_family_is_reported_once_and_stays_chosen() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    std::fs::write(directory.path().join("jp.ttf"), JAPANESE)?;
    let installed = discover(&[directory.path().to_path_buf()]).families;
    assert_eq!(installed.len(), 1);
    let name = installed[0].name.clone();

    let mut driver = TestDriver::new(Document::new(8, 8)?);
    let mut params = driver.app.tool_settings.text_params();
    params.family = name.clone();
    driver.app.tool_settings.set_text_params(params);

    // The search finds nothing: a message, and the choice is kept.
    driver.app.set_installed_fonts(&[]);
    let (message, _) = driver.app.notice.clone().expect("a notice");
    assert!(message.contains(&name), "{message}");
    assert_eq!(driver.app.tool_settings.text_params().family, name);

    // It does not say it again.
    driver.app.clear_notice();
    driver.app.set_installed_fonts(&[]);
    assert!(driver.app.notice.is_none());

    // Installed again, the family is offered and still the one chosen.
    driver.app.set_installed_fonts(&installed);
    assert!(driver.app.font_catalog.offers(&name));
    assert_eq!(driver.app.tool_settings.text_params().family, name);
    assert!(driver.app.notice.is_none());
    Ok(())
}

#[test]
fn a_family_that_is_installed_raises_no_message() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    std::fs::write(directory.path().join("jp.ttf"), JAPANESE)?;
    let installed = discover(&[directory.path().to_path_buf()]).families;
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    let mut params = driver.app.tool_settings.text_params();
    params.family = installed[0].name.clone();
    driver.app.tool_settings.set_text_params(params);
    driver.app.set_installed_fonts(&installed);
    assert!(driver.app.notice.is_none());
    Ok(())
}
