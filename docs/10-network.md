# 10. Networking

Files: `kernel/src/net/` (`ne2k.rs`, `mod.rs`, `dhcp.rs`, `dns.rs`, `tcp.rs`), `kernel/src/apps/netcmds.rs`

Ajanta has its own TCP/IP stack. In the terminal:

```
ifconfig                      address from DHCP, gateway, DNS, frame counts
ping 192.168.86.1             ICMP echo
host example.com              DNS lookup
wget -O lic.txt http://raw.githubusercontent.com/copy/v86/master/LICENSE
```

## The card

v86 emulates an NE2000-compatible card (RTL8029, PCI `10ec:8029`). It has 16 KiB of its own memory in 256-byte pages: pages `0x40`-`0x45` hold the frame being sent, `0x46`-`0x7F` are a ring the card fills with received frames, each with a 4-byte header (status, next page, length). The CPU reaches card memory through "remote DMA": set an address and a byte count, then read or write the data port that many times. The MAC address is read from the card's PROM, which stores each byte twice.

The driver polls instead of taking interrupts: a task called `net` drains the ring every 10 ms. At this traffic level it costs nothing measurable and keeps the driver short.

## Layers

| Layer | What is implemented |
|---|---|
| Ethernet | send and receive, broadcast |
| ARP | requests with retry, replies to requests for our address, a cache learned from every ARP packet seen |
| IPv4 | header with checksum, routing to the gateway for non-local addresses, no fragmentation (DF set) |
| ICMP | echo request and reply both ways, so `ping` works and Ajanta answers pings |
| UDP | send with checksum over the pseudo header, per-port receive queues |
| DHCP | DISCOVER, OFFER, REQUEST, ACK; takes address, mask, router and DNS server |
| DNS | one A-record question, handles name compression in answers |
| TCP | client side: handshake with an MSS option, sending with acknowledgement and up to three retransmissions, in-order receive with ACKs, FIN and RST |

## TCP in more detail

A connection is a record with the four-tuple, `snd_una`, `snd_nxt`, `rcv_nxt`, a receive buffer and flags for FIN and RST. `connect` sends SYN and waits for SYN+ACK (resending twice). `send` splits data into 1200-byte segments and waits for each to be acknowledged before the next (a stop-and-wait sender; a sliding window would be the next step). The receive path accepts only the segment it expects (`seq == rcv_nxt`); anything else is dropped and re-acknowledged, which makes the sender retransmit. Every segment carries a correct checksum over the IPv4 pseudo header.

## What is on the other side

In the browser, v86's "fetch" network adapter plays the router. It answers DHCP, ARP and pings itself, answers every DNS question with `192.168.87.1`, and turns a TCP connection to port 80 into a `fetch()` call by reading the HTTP request's `Host` header. So `wget` really goes out to the internet, but through the browser, which means:

- The browser upgrades the request to HTTPS on an HTTPS page, and the site has to allow cross-origin requests (CORS). `raw.githubusercontent.com` and `api.github.com` do; many sites do not, and `wget` then prints the emulator's error page.
- `host` always shows `192.168.87.1`, because the emulator answers DNS itself.

Everything up to the Ethernet frame is Ajanta's own code; the emulator only sees frames.

The **Reader** app is built on the same `http_get`: it fetches a page, turns the HTML into blocks of text (`apps/html.rs` walks the tags, starts blocks at block elements, keeps headings and links, decodes entities and maps common UTF-8 letters onto the VGA font), wraps it to the window and makes links clickable. The start page links to Wikipedia's REST API, which allows cross-origin requests.

## Questions to expect

- *What does ARP do and why cache it?* It maps an IPv4 address to a MAC address on the local network. Without a cache every packet would wait for a broadcast round trip.
- *Why the pseudo header in the TCP checksum?* It ties the segment to the IP addresses and protocol, so a segment delivered to the wrong host fails the check.
- *What would a real TCP still need?* A sliding send window, retransmission timers based on measured round trip time, buffering out-of-order segments, congestion control, and the passive side (listen and accept).
