//! Native Windows Graphics Capture for covered GPU-rendered whitelist windows.
use std::{
    marker::PhantomData,
    rc::Rc,
    sync::{Once, OnceLock},
};
use windows::{
    core::{factory, w, Interface, PCWSTR},
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        Imaging::{BitmapAlphaMode, ISoftwareBitmapStatics, SoftwareBitmap},
    },
    Storage::Streams::{Buffer, DataReader, IBufferFactory, IDataReaderStatics},
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_SDK_VERSION,
            },
            Dxgi::IDXGIDevice,
        },
        System::{
            LibraryLoader::{
                GetModuleHandleExW, LoadLibraryExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                GET_MODULE_HANDLE_EX_FLAG_PIN, LOAD_LIBRARY_SEARCH_SYSTEM32,
            },
            WinRT::{
                Direct3D11::CreateDirect3D11DeviceFromDXGIDevice,
                Graphics::Capture::IGraphicsCaptureItemInterop, RoInitialize, RoUninitialize,
                RO_INIT_MULTITHREADED,
            },
        },
    },
};
pub struct WgcCapture<'a> {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    device: IDirect3DDevice,
    size: windows::Graphics::SizeInt32,
    _apartment: &'a WgcApartment,
}
/// Keep WinRT initialized and reuse one D3D11 device on the capture thread between sessions.
pub struct WgcApartment {
    device: std::cell::RefCell<Option<IDirect3DDevice>>,
    _not_send: PhantomData<Rc<()>>,
}

// windows-rs caches agile factories for the process. When the last WinRT thread
// exits, their backing DLLs can unload before the next readback uses that cache.
fn pin_factory_module(factory: impl Interface) -> windows::core::Result<()> {
    let mut module = HMODULE::default();
    // FROM_ADDRESS treats the pointer as an address, not a string. The live
    // factory owns this vtable for the duration of the call.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            PCWSTR(std::ptr::from_ref(factory.vtable()).cast()),
            &mut module,
        )
    }
}

fn create_wgc_device() -> windows::core::Result<IDirect3DDevice> {
    unsafe {
        let mut d3d: Option<ID3D11Device> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            None,
        )?;
        let dxgi: IDXGIDevice = d3d.ok_or_else(windows::core::Error::from_thread)?.cast()?;
        CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()
    }
}

impl WgcApartment {
    pub fn new() -> windows::core::Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self {
            device: std::cell::RefCell::new(None),
            _not_send: PhantomData,
        })
    }

    fn device(&self, recreate: bool) -> windows::core::Result<IDirect3DDevice> {
        if recreate {
            if let Some(old) = self.device.borrow_mut().take() {
                let _ = old.Close();
            }
        }
        if let Some(existing) = self.device.borrow().as_ref() {
            return Ok(existing.clone());
        }
        let fresh = create_wgc_device()?;
        *self.device.borrow_mut() = Some(fresh.clone());
        Ok(fresh)
    }
}

impl Drop for WgcApartment {
    fn drop(&mut self) {
        if let Some(device) = self.device.borrow_mut().take() {
            let _ = device.Close();
        }
        unsafe { RoUninitialize() };
    }
}

impl<'a> WgcCapture<'a> {
    pub fn new(apartment: &'a WgcApartment, window: isize) -> windows::core::Result<Self> {
        unsafe {
            let interop: IGraphicsCaptureItemInterop =
                factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            // WGC can still execute a callback after Close and RoUninitialize.
            // Keep one loader reference to the Windows implementation until process exit.
            static CAPTURE_LIBRARY: Once = Once::new();
            CAPTURE_LIBRARY.call_once(|| {
                if let Err(error) = LoadLibraryExW(
                    w!("GraphicsCapture.dll"),
                    None,
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                ) {
                    crate::diagnostics::line(&format!(
                        "WGC_LIBRARY_RETAIN_FAILED code=0x{:08X}",
                        error.code().0
                    ));
                }
            });
            let item: GraphicsCaptureItem = interop.CreateForWindow(HWND(window as _))?;
            let size = item.Size()?;
            // PIN is idempotent. Only mark success after all three factories
            // are ready, so a transient activation error can be retried.
            static READBACK_MODULES: OnceLock<()> = OnceLock::new();
            if READBACK_MODULES.get().is_none() {
                pin_factory_module(factory::<SoftwareBitmap, ISoftwareBitmapStatics>()?)?;
                pin_factory_module(factory::<Buffer, IBufferFactory>()?)?;
                pin_factory_module(factory::<DataReader, IDataReaderStatics>()?)?;
                let _ = READBACK_MODULES.set(());
            }
            let mut device = apartment.device(false)?;
            let pool = match Direct3D11CaptureFramePool::CreateFreeThreaded(
                &device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            ) {
                Ok(pool) => pool,
                Err(_) => {
                    device = apartment.device(true)?;
                    Direct3D11CaptureFramePool::CreateFreeThreaded(
                        &device,
                        DirectXPixelFormat::B8G8R8A8UIntNormalized,
                        2,
                        size,
                    )?
                }
            };
            let session = match pool.CreateCaptureSession(&item) {
                Ok(session) => session,
                Err(error) => {
                    let _ = pool.Close();
                    return Err(error);
                }
            };
            let capture = Self {
                pool,
                session,
                device,
                size,
                _apartment: apartment,
            };
            // From here, setup errors go through the same close order as normal release.
            capture.session.SetIsCursorCaptureEnabled(false)?;
            let _ = capture.session.SetIsBorderRequired(false);
            capture.session.StartCapture()?;
            Ok(capture)
        }
    }
    pub fn read(&mut self) -> windows::core::Result<Option<(i32, i32, Vec<u8>)>> {
        let mut latest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(previous) = latest.replace(frame) {
                let _ = previous.Close();
            }
        }
        let Some(frame) = latest else { return Ok(None) };
        let result = (|| {
            let size = frame.ContentSize()?;
            if size.Width <= 0 || size.Height <= 0 {
                return Ok(None);
            }
            if size != self.size {
                self.size = size;
                self.pool.Recreate(
                    &self.device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    size,
                )?;
                return Ok(None);
            }
            let surface = frame.Surface()?;
            let software = SoftwareBitmap::CreateCopyWithAlphaFromSurfaceAsync(
                &surface,
                BitmapAlphaMode::Premultiplied,
            )?
            .join()?;
            let result = (|| {
                let width = software.PixelWidth()?;
                let height = software.PixelHeight()?;
                if width != size.Width || height != size.Height {
                    return Ok(None);
                }
                let count = width as u64 * height as u64 * 4;
                if count > 400_000_000 {
                    return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                        0x8007000eu32 as i32,
                    )));
                }
                let buffer = Buffer::Create(count as u32)?;
                software.CopyToBuffer(&buffer)?;
                let reader = DataReader::FromBuffer(&buffer)?;
                let mut pixels = vec![0u8; count as usize];
                reader.ReadBytes(&mut pixels)?;
                let _ = reader.Close();
                Ok(Some((width, height, pixels)))
            })();
            let _ = software.Close();
            result
        })();
        let _ = frame.Close();
        result
    }
}
impl Drop for WgcCapture<'_> {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
