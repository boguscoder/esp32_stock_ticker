# ESP32-C6 Stock Ticker

A `no_std` quote ticker for the **Waveshare ESP32-C6-LCD-1.47** board.

All quotes come from Yahoo Finance (`query1.finance.yahoo.com`) via HTTPS,
one chart request per symbol per cycle, trusting only the pinned DigiCert
Global Root G2. Data refresh every 30 s while the display cycles through
the tickers.
