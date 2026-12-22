//! The Hugging Face token and the key for other devices, in Windows' Credential
//! Manager. They are passwords, so they are never in the settings file or the
//! log.

use std::{io, ptr, slice};

use windows_sys::Win32::{
    Foundation::ERROR_NOT_FOUND,
    Security::{
        Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
            CredReadW, CredWriteW,
        },
        Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    },
};

use crate::files;

#[derive(Clone, Debug)]
pub enum Secret {
    HuggingFace,
    /// What other devices have to give to use the model.
    Sharing,
    /// What the server at this address asks for.
    Server(String),
}

fn target(secret: Secret) -> Vec<u16> {
    let app = if files::is_test_run() || cfg!(test) {
        "ModelLauncher.Test"
    } else {
        "ModelLauncher"
    };
    let name = match secret {
        Secret::HuggingFace => "huggingface".to_string(),
        Secret::Sharing => "sharing".to_string(),
        Secret::Server(address) => format!("server/{address}"),
    };
    format!("{app}/{name}").encode_utf16().chain([0]).collect()
}

/// A new key that nobody can guess.
pub fn new_key() -> io::Result<String> {
    let mut bytes = [0u8; 24];
    // SAFETY: the length is the buffer's. Without an algorithm of its own the
    // flag has Windows choose its best.
    let status = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(io::Error::other(format!("no random numbers ({status:#x})")));
    }
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("ml-{hex}"))
}

pub fn read(secret: Secret) -> Option<String> {
    let mut found: *mut CREDENTIALW = ptr::null_mut();
    // SAFETY: the name ends in a zero, and what is found is freed once copied.
    unsafe {
        if CredReadW(target(secret).as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
            return None;
        }
        let size = (*found).CredentialBlobSize as usize;
        let token = match size {
            0 => None,
            _ => {
                String::from_utf8(slice::from_raw_parts((*found).CredentialBlob, size).into()).ok()
            }
        };
        CredFree(found.cast());
        token
    }
}

/// Keep `token` as the secret, or none.
pub fn write(secret: Secret, token: Option<&str>) -> io::Result<()> {
    let mut target = target(secret);
    let done = match token {
        Some(token) => {
            let mut blob = token.as_bytes().to_vec();
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            // SAFETY: everything it points to outlives the call.
            unsafe { CredWriteW(&credential, 0) }
        }
        // SAFETY: the name ends in a zero.
        None => unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) },
    };
    let error = io::Error::last_os_error();
    let was_gone = token.is_none() && error.raw_os_error() == Some(ERROR_NOT_FOUND as i32);
    if done != 0 || was_gone {
        Ok(())
    } else {
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_kept_replaced_and_removed() {
        let set = |token| write(Secret::HuggingFace, token).unwrap();
        let get = || read(Secret::HuggingFace);
        set(None);
        assert_eq!(get(), None);
        set(Some("hf_one"));
        set(Some("hf_two"));
        assert_eq!(get().as_deref(), Some("hf_two"));
        set(None);
        set(None);
        assert_eq!(get(), None);
    }

    #[test]
    fn every_key_is_new() {
        let (one, two) = (new_key().unwrap(), new_key().unwrap());
        assert!(one != two && one.len() == 51);
    }
}
