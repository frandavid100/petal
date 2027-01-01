//! Presentaciones con contraseña: abrirlas, protegerlas y quitarles la protección. El cifrado es de
//! `craft-offcrypto`, de los autores del motor. La contraseña solo está en memoria, en su pestaña.
use std::{path::Path, rc::Rc};

use craft_offcrypto as crypto;
use gtk::prelude::*;
use posy_ui::dialogs::{self, Protection};
use zeroize::Zeroizing;

use crate::{files, recovery, t, tab::Tab};

pub type Password = Rc<Zeroizing<String>>;

/// Por qué no se ha podido leer un archivo.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// Hace falta la contraseña, o la que se ha dado no es la buena.
    Password,
    /// Tiene una protección que Petal no sabe leer, como la de los `.ppt` antiguos.
    Unsupported,
    Other(String),
}

impl From<String> for Error {
    fn from(error: String) -> Self {
        // El motor solo dice con este texto que un `.ppt` está cifrado.
        if error.ends_with("can't open password-protected presentations yet.") {
            return Self::Unsupported;
        }
        Self::Other(error)
    }
}

impl From<crypto::Error> for Error {
    fn from(error: crypto::Error) -> Self {
        match error {
            crypto::Error::PasswordRequired | crypto::Error::WrongPassword => Self::Password,
            crypto::Error::Unsupported(_) => Self::Unsupported,
            other => Self::Other(other.to_string()),
        }
    }
}

impl Error {
    /// Lo que se cuenta a quien quería abrir `path`.
    pub fn detail(&self, path: &Path) -> &'static str {
        match self {
            _ if !path.exists() => t!("The file is no longer in its folder."),
            Self::Unsupported => {
                t!("It is protected in a way Petal can’t read, like old PowerPoint files.")
            }
            _ if files::is_open_document(path) => t!(
                "Petal can’t open OpenDocument presentations (.odp) yet. Save it as .pptx in another app to open it here."
            ),
            _ => t!("The file may be damaged, or not be a presentation."),
        }
    }
}

pub fn is_encrypted(bytes: &[u8]) -> bool {
    crypto::is_encrypted(bytes)
}

/// El contenido de un archivo, descifrado si hace falta.
pub fn open(bytes: Vec<u8>, password: Option<&str>) -> Result<Vec<u8>, Error> {
    if !is_encrypted(&bytes) {
        return Ok(bytes);
    }
    Ok(crypto::decrypt(&bytes, password)?)
}

/// Lo que se escribe en el disco: cifrado si hay contraseña.
pub fn seal(bytes: Vec<u8>, password: Option<&str>) -> Result<Vec<u8>, String> {
    match password {
        Some(password) => {
            let bytes = Zeroizing::new(bytes);
            crypto::encrypt(&bytes, password).map_err(|e| e.to_string())
        }
        None => Ok(bytes),
    }
}

/// Lee algo con `read`, pidiendo la contraseña mientras haga falta. Devuelve también la que valió.
/// Nada si se cancela.
pub async fn ask<T>(
    parent: &impl IsA<gtk::Widget>,
    name: &str,
    read: impl AsyncFn(Option<Password>) -> Result<T, Error>,
) -> Option<(Result<T, Error>, Option<Password>)> {
    let mut password: Option<Password> = None;
    loop {
        match read(password.clone()).await {
            Err(Error::Password) => {
                let answer = dialogs::ask_password(parent, name, password.is_some()).await?;
                password = Some(Rc::new(Zeroizing::new(answer)));
            }
            other => return Some((other, password)),
        }
    }
}

/// Pone, cambia o quita la contraseña de la presentación. Vale desde que se guarda.
pub async fn protect(tab: Rc<Tab>) {
    let protected = tab.password.borrow().is_some();
    let answer = dialogs::ask_protection(&tab.root, protected, "").await;
    // El menú del que se venía ya no está: sin esto, nadie recibiría el teclado.
    tab.canvas.grab_focus();
    let password = match answer {
        Protection::Cancel => return,
        Protection::Remove => None,
        Protection::Set(password) => {
            if crypto::check_password(&password).is_err() {
                tab.toast(t!("The password is too long."));
                return;
            }
            Some(Rc::new(Zeroizing::new(password)))
        }
    };
    let text = match &password {
        Some(_) => t!("Save the presentation to protect the file"),
        None => t!("Save the presentation to remove the password"),
    };
    tab.password.replace(password);
    // La copia que hubiera está sin cifrar, o con la contraseña anterior.
    recovery::renew(tab.uid.get());
    tab.changed();
    tab.toast(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_and_opened() {
        let sealed = seal(b"PK\x03\x04 hola".to_vec(), Some("ñandú")).unwrap();
        assert!(is_encrypted(&sealed));
        assert_eq!(open(sealed.clone(), None), Err(Error::Password));
        assert_eq!(open(sealed.clone(), Some("nandu")), Err(Error::Password));
        assert_eq!(open(sealed, Some("ñandú")).unwrap(), b"PK\x03\x04 hola");
        let plain = seal(b"hola".to_vec(), None).unwrap();
        assert_eq!(open(plain, Some("sobra")).unwrap(), b"hola");
    }

    #[test]
    fn open_document_is_not_damaged() {
        let folder = std::env::temp_dir().join(format!("petal-odp-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let other = Error::Other(String::new());
        let detail = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            other.detail(&path)
        };
        let odp = b"PK\x03\x04 mimetypeapplication/vnd.oasis.opendocument.presentationPK";
        let yet = detail("a.ODP", b"PK");
        assert!(yet.contains(".odp"), "{yet}");
        assert_eq!(detail("otro nombre.pptx", odp), yet);
        assert!(!detail("a.pptx", b"PK").contains(".odp"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Si el motor cambia su aviso, los `.ppt` cifrados se darían por dañados.
    #[test]
    fn the_engine_still_says_it_the_same_way() {
        let sealed = seal(b"PK".to_vec(), Some("a")).unwrap();
        let error = deckcraft_engine::cmd::file::loaded_file("a.pptx", &sealed).unwrap_err();
        assert_eq!(Error::from(error.to_string()), Error::Unsupported);
    }
}
