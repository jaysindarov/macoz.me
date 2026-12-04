//! The first page of a PDF as PNG bytes, from Windows' own PDF renderer (`Windows.Data.Pdf`).
//! The shell has no PDF thumbnail without a handler such as Edge's, so Spotlight asks directly.

use anyhow::{Context, Result};
use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

/// Render page 1 of the PDF at `path`, `width` pixels wide, as PNG data. Blocks until done, so
/// call it from a worker thread.
pub fn first_page_png(path: &str, width: u32) -> Result<Vec<u8>> {
    // The WinRT calls block on async results, which an STA thread must not do; give them their
    // own thread in the multithreaded apartment.
    let path = path.to_string();
    std::thread::Builder::new()
        .name("macoz-pdf".into())
        .spawn(move || {
            use windows::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED,
            };
            // SAFETY: balanced below on this thread.
            let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let out = render(&path, width);
            if init.is_ok() {
                // SAFETY: matches the successful init above.
                unsafe { CoUninitialize() };
            }
            out
        })
        .context("starting the PDF thread")?
        .join()
        .map_err(|_| anyhow::anyhow!("the PDF thread panicked"))?
}

fn render(path: &str, width: u32) -> Result<Vec<u8>> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))
        .context("opening the PDF")?
        .get()
        .context("opening the PDF")?;
    let doc = PdfDocument::LoadFromFileAsync(&file)
        .context("reading the PDF")?
        .get()
        .context("reading the PDF (damaged or password protected?)")?;
    let page = doc.GetPage(0).context("the PDF has no pages")?;
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(width)?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .get()
        .context("drawing the PDF page")?;
    let size = stream.Size()? as u32;
    stream.Seek(0)?;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.get()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
