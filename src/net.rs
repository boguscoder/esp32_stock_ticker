use crate::quotes::{parse_chart, Quote, SYMBOLS, SYMBOL_COUNT};
use core::cell::Cell;
use embassy_executor::Spawner;
use embassy_net::{tcp::client::TcpClientState, Stack};
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use embassy_time::{with_timeout, Duration, Timer};
use esp_hal::peripherals::WIFI;
use esp_radio::wifi::WifiController;

pub static QUOTES: Mutex<CriticalSectionRawMutex, Cell<[Option<Quote>; SYMBOL_COUNT]>> =
    Mutex::new(Cell::new([const { None }; SYMBOL_COUNT]));

pub const POLL_INTERVAL: Duration = Duration::from_secs(30);
const QUOTE_SOURCE: &str = "query1.finance.yahoo.com";
const USER_AGENT: &str = "stock-ticker/0.1";
const MAX_CONSECUTIVE_FAILURES: u32 = 5;
const FETCH_TIMEOUT: Duration = Duration::from_secs(25);
const CA_DER: &[u8] = include_bytes!("digicert_global_root_g2.der");

pub fn start_networking(wifi_peripheral: WIFI<'static>, spawner: Spawner) {
    let (controller, stack) = waveshare_net::start_station(
        wifi_peripheral,
        env!("WIFI_SSID"),
        env!("WIFI_PASS"),
        spawner,
    );

    spawner.spawn(refresh_task(controller, stack).unwrap());
}

#[embassy_executor::task]
async fn refresh_task(mut controller: WifiController<'static>, stack: Stack<'static>) {
    let (tcp_state, rx) = waveshare_net::http_buffers();
    let (tls_read, tls_write) = waveshare_net::tls_buffers();

    let mut associated = false;
    let mut consecutive_failures = 0u32;

    loop {
        if !associated {
            if !waveshare_net::connect_with_retries(&mut controller, 5, Duration::from_secs(10))
                .await
            {
                Timer::after(POLL_INTERVAL).await;
                continue;
            }
            associated = true;
        }

        // Online = the stack holds an address, not just an association.
        waveshare_net::wait_for_ip(&stack, Duration::from_millis(250), 40).await;

        // A symbol that fails leaves its slot None: the merge keeps the last
        // good quote there, and the cycle counts as healthy if anything parsed.
        let mut out = [const { None }; SYMBOL_COUNT];
        let _ = with_timeout(
            FETCH_TIMEOUT,
            fetch_quotes(stack, tcp_state, rx, tls_read, tls_write, &mut out),
        )
        .await;

        if out.iter().any(|q| q.is_some()) {
            QUOTES.lock(|q| {
                let mut cur = q.get();
                for (slot, fresh) in cur.iter_mut().zip(out) {
                    if let Some(fresh) = fresh {
                        *slot = Some(fresh);
                    }
                }
                q.set(cur);
            });
            consecutive_failures = 0;
        } else {
            consecutive_failures += 1;
        }

        if consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
            let _ = controller.disconnect_async().await;
            associated = false;
            consecutive_failures = 0;
        } else {
            Timer::after(POLL_INTERVAL).await;
        }
    }
}

async fn fetch_quotes(
    stack: Stack<'_>,
    tcp_state: &'static TcpClientState<1, 2048, 2048>,
    rx: &mut [u8],
    tls_read: &mut [u8],
    tls_write: &mut [u8],
    out: &mut [Option<Quote>; SYMBOL_COUNT],
) {
    // The chart endpoint serves one symbol per request; fetch them in turn.
    // A failure skips its slot instead of aborting the cycle, so one bad
    // fetch can't discard the others' fresh quotes.
    for (i, sym) in SYMBOLS.iter().enumerate() {
        let Some(url) = quote_url(sym.label) else {
            continue;
        };
        if let Some(body) = waveshare_net::http_get_secure(
            stack,
            tcp_state,
            rx,
            waveshare_net::TlsParams {
                read_buffer: &mut *tls_read,
                write_buffer: &mut *tls_write,
                ca_der: CA_DER,
            },
            url.as_str(),
            &[("User-Agent", USER_AGENT)],
        )
        .await
        {
            out[i] = parse_chart(body);
        }
    }
}

fn quote_url(label: &str) -> Option<heapless::String<128>> {
    let mut url = heapless::String::<128>::new();
    url.push_str("https://").ok()?;
    url.push_str(QUOTE_SOURCE).ok()?;
    url.push_str("/v8/finance/chart/").ok()?;
    url.push_str(label).ok()?;
    url.push_str("?interval=1d&range=1d").ok()?;
    Some(url)
}
