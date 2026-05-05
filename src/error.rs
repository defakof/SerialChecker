use std::fmt;

#[derive(Debug)]
pub enum Error {
    Os(u32),
    Utf8(std::string::FromUtf8Error),
    NulInString,
    NoDevices,
    WmiInit(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Os(code) => write!(f, "OS error {code:#010x}"),
            Error::Utf8(e) => write!(f, "UTF-8 error: {e}"),
            Error::NulInString => write!(f, "unexpected NUL in string"),
            Error::NoDevices => write!(f, "no devices found"),
            Error::WmiInit(s) => write!(f, "WMI init error: {s}"),
        }
    }
}

impl From<std::string::FromUtf8Error> for Error {
    fn from(e: std::string::FromUtf8Error) -> Self {
        Error::Utf8(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
