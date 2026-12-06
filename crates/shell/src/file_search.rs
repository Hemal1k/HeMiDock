//! Files and folders from the index of Windows Search, by their name, as `SearchEngine.Files` of the original: the same
//! SQL through OLE DB (`Search.CollatorDSO`). Waits for the index: not on the thread of the windows.

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Search::{
    DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM, DBPART_LENGTH,
    DBPART_STATUS, DBPART_VALUE, DBSTATUS_S_OK, DBSTATUS_S_TRUNCATED, DBTYPE_WSTR, HACCESSOR,
    IAccessor, ICommand, ICommandText, IDBCreateCommand, IDBCreateSession, IDBInitialize,
    IDataInitialize, IRowset, MSDAINITIALIZE,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, Result};

/// A file or folder found: its name, its path as on the disk, the path Windows shows (folder names translated).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub path: String,
    pub shown: String,
    pub folder: bool,
}

/// What is not shown: settings of apps, shortcuts of Start, the recycle bin, Windows itself, shortcuts.
fn hidden(path: &str) -> bool {
    let lower = path.to_lowercase();
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    lower.contains(r"\appdata\")
        || lower.contains(r"\start menu\")
        || lower.contains(r"\$recycle.bin")
        || lower.starts_with(&windows.to_lowercase())
        || lower.ends_with(".lnk")
}

/// The query: ' doubled (a text of SQL), the wildcards of LIKE in brackets, searched for as they are.
fn sql(text: &str) -> String {
    let safe = text
        .replace('\'', "''")
        .replace('[', "[[]")
        .replace('%', "[%]")
        .replace('_', "[_]");
    format!(
        "SELECT TOP 40 System.ItemNameDisplay, System.ItemPathDisplay, System.ItemUrl FROM SystemIndex \
         WHERE SCOPE='file:' AND System.ItemNameDisplay LIKE '%{safe}%' ORDER BY System.DateModified DESC"
    )
}

/// The dialect of the command: the default one of the provider.
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

/// The longest text of a column, in UTF-16 units.
const TEXT: usize = 1024;

/// One column as OLE DB writes it into the row.
#[repr(C)]
struct Column {
    status: u32,
    length: usize,
    value: [u16; TEXT],
}

#[repr(C)]
struct Row {
    columns: [Column; 3],
}

impl Column {
    fn text(&self) -> Option<String> {
        let fine =
            self.status == DBSTATUS_S_OK.0 as u32 || self.status == DBSTATUS_S_TRUNCATED.0 as u32;
        let units = (self.length / 2).min(TEXT);
        fine.then(|| String::from_utf16_lossy(&self.value[..units]))
            .map(|s| s.trim_end_matches('\0').to_string())
    }
}

/// The rows of the query: name, shown path, address.
fn rows(text: &str) -> Result<Vec<[Option<String>; 3]>> {
    // SAFETY: COM on this thread; the row buffer has the layout of the bindings, the rows are released.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
        let mut source: Option<IUnknown> = None;
        let connection =
            HSTRING::from("Provider=Search.CollatorDSO;Extended Properties='Application=Windows';");
        init.GetDataSource(
            None,
            CLSCTX_INPROC_SERVER.0,
            &connection,
            &IDBInitialize::IID,
            &mut source,
        )?;
        let source: IDBInitialize = source.ok_or_else(windows::core::Error::empty)?.cast()?;
        source.Initialize()?;
        let session: IDBCreateCommand = source
            .cast::<IDBCreateSession>()?
            .CreateSession(None, &IDBCreateCommand::IID)?
            .cast()?;
        let command: ICommandText = session.CreateCommand(None, &ICommandText::IID)?.cast()?;
        command.SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql(text)))?;
        let mut result: Option<IUnknown> = None;
        command
            .cast::<ICommand>()?
            .Execute(None, &IRowset::IID, None, None, Some(&mut result))?;
        let rowset: IRowset = result.ok_or_else(windows::core::Error::empty)?.cast()?;
        let size = size_of::<Column>();
        let bindings: Vec<DBBINDING> = (0..3)
            .map(|i| DBBINDING {
                iOrdinal: i + 1,
                obStatus: i * size,
                obLength: i * size + std::mem::offset_of!(Column, length),
                obValue: i * size + std::mem::offset_of!(Column, value),
                dwPart: (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32,
                dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
                eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
                cbMaxLen: TEXT * 2,
                wType: DBTYPE_WSTR.0 as u16,
                ..DBBINDING::default()
            })
            .collect();
        let accessor: IAccessor = rowset.cast()?;
        let mut handle = HACCESSOR::default();
        accessor.CreateAccessor(
            DBACCESSOR_ROWDATA.0 as u32,
            bindings.len(),
            bindings.as_ptr(),
            size_of::<Row>(),
            &mut handle,
            None,
        )?;
        let mut list = vec![];
        let mut row: Box<Row> = Box::new(std::mem::zeroed());
        loop {
            let mut handles = [0usize; 1];
            let mut got = 0usize;
            let mut array = [handles.as_mut_ptr()];
            if rowset.GetNextRows(0, 0, &mut got, &mut array).is_err() || got == 0 {
                break;
            }
            let read = rowset.GetData(handles[0], handle, (&raw mut *row).cast());
            let _ = rowset.ReleaseRows(
                1,
                handles.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if read.is_ok() {
                list.push(row.columns.each_ref().map(Column::text));
            }
        }
        let _ = accessor.ReleaseAccessor(handle, None);
        Ok(list)
    }
}

/// At most `most` files and folders whose name contains the text (2 letters at least), the newest first; empty when
/// the index is off.
pub fn find(text: &str, most: usize) -> Vec<Found> {
    let text = text.trim();
    if text.chars().count() < 2 {
        return vec![];
    }
    let Ok(rows) = rows(text) else {
        return vec![];
    };
    let mut list = vec![];
    for [name, shown, url] in rows {
        let (Some(name), Some(shown)) = (name, shown) else {
            continue;
        };
        // the path as it is on the disk: the shown one has the folder names in the language of Windows
        let real = url
            .filter(|u| u.to_lowercase().starts_with("file:"))
            .map(|u| u[5..].replace('/', "\\"));
        let path = real
            .filter(|p| std::path::Path::new(p).exists())
            .unwrap_or_else(|| shown.clone());
        if name.is_empty() || path.is_empty() || hidden(&path) {
            continue;
        }
        let folder = std::path::Path::new(&path).is_dir();
        list.push(Found {
            name,
            path,
            shown,
            folder,
        });
        if list.len() >= most {
            break;
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_shown() {
        assert!(hidden(r"C:\Users\A\AppData\Local\x.txt"));
        assert!(hidden(r"C:\Users\A\Desktop\x.lnk"));
        assert!(!hidden(r"C:\Users\A\Documents\x.txt"));
        assert!(sql("my_file 'a' [x] 5%").contains("LIKE '%my[_]file ''a'' [[]x] 5[%]%'"));
    }

    /// Asks the real index (nothing changes); found or not, it must not fail.
    #[test]
    fn the_index_answers() {
        let found = find("readme", 8);
        assert!(found.len() <= 8);
        assert!(found.iter().all(|f| !hidden(&f.path)));
        eprintln!("{:?}", rows("readme").map(|r| r.len()));
    }
}
