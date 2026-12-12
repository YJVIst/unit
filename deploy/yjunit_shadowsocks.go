// YJunit TCP-only Shadowsocks adapters. Protocol crypto and replay checks remain
// in the upstream sing-shadowsocks service. Distributed under sing-box's GPL.
package shadowsocks

import (
	"bufio"
	"bytes"
	"context"
	"encoding/base64"
	"errors"
	"io"
	"net"
	"net/http"
	"strings"
	"sync"
	"time"

	SS "github.com/sagernet/sing-shadowsocks"
	S22 "github.com/sagernet/sing-shadowsocks/shadowaead_2022"
	"github.com/sagernet/sing/common/auth"
	"github.com/sagernet/sing/common/buf"
	M "github.com/sagernet/sing/common/metadata"
	N "github.com/sagernet/sing/common/network"
	"golang.org/x/crypto/chacha20poly1305"
)

// ChaCha20's standard wire format has no AES multi-user identity header. Select
// the user's upstream service by authenticating the fixed first chunk. Never
// route plaintext here; the selected service repeats full validation and replay checks.
// Limit simultaneous O(users) key scans and bound configured users for this mode.
var yjunitSSScans = make(chan struct{}, 8)
var errYJunitSS = errors.New("Shadowsocks authentication rejected")

type yjunitSSUser struct {
	id      multiUser
	key     []byte
	service SS.Service
}
type yjunitChaCha struct {
	mu      sync.RWMutex
	users   []yjunitSSUser
	handler SS.Handler
	clock   func() time.Time
	timeout int64
}

func (s *yjunitChaCha) Name() string                          { return "2022-blake3-chacha20-poly1305" }
func (s *yjunitChaCha) NewError(ctx context.Context, e error) { s.handler.NewError(ctx, e) }
func (s *yjunitChaCha) NewPacket(_ context.Context, _ N.PacketConn, _ *buf.Buffer, _ M.Metadata) error {
	return errors.New("YJunit Shadowsocks is TCP only")
}
func (s *yjunitChaCha) UpdateUsersWithPasswords(ids []multiUser, passwords []string) error {
	keys := make([][]byte, len(passwords))
	for i, p := range passwords {
		k, e := base64.StdEncoding.DecodeString(p)
		if e != nil {
			return e
		}
		keys[i] = k
	}
	return s.UpdateUsers(ids, keys)
}
func (s *yjunitChaCha) UpdateUsers(ids []multiUser, keys [][]byte) error {
	if len(ids) != len(keys) || len(ids) > 10000 {
		return errors.New("ChaCha20 requires at most 10000 users")
	}
	users := make([]yjunitSSUser, 0, len(ids))
	seen := make(map[string]bool)
	for i, id := range ids {
		if len(keys[i]) != 32 || seen[string(keys[i])] {
			return errors.New("invalid or duplicate user key")
		}
		seen[string(keys[i])] = true
		service, e := S22.NewService(s.Name(), keys[i], s.timeout, s.handler, s.clock)
		if e != nil {
			return e
		}
		users = append(users, yjunitSSUser{id, append([]byte(nil), keys[i]...), service})
	}
	s.mu.Lock()
	s.users = users
	s.mu.Unlock()
	return nil
}
func (s *yjunitChaCha) NewConnection(ctx context.Context, c net.Conn, m M.Metadata) error {
	header := make([]byte, 32+16+S22.RequestHeaderFixedChunkLength)
	if _, e := io.ReadFull(c, header); e != nil {
		return e
	}
	select {
	case yjunitSSScans <- struct{}{}:
	default:
		return errYJunitSS
	}
	s.mu.RLock()
	users := s.users
	s.mu.RUnlock()
	var selected *yjunitSSUser
	for i := range users {
		if ctx.Err() != nil {
			break
		}
		key := S22.SessionKey(users[i].key, header[:32], 32)
		a, e := chacha20poly1305.New(key)
		if e != nil {
			continue
		}
		if _, e = a.Open(nil, make([]byte, a.NonceSize()), header[32:], nil); e == nil {
			selected = &users[i]
			break
		}
	}
	<-yjunitSSScans
	if selected == nil {
		return errYJunitSS
	}
	replay := &yjunitReplayConn{Conn: c, reader: io.MultiReader(bytes.NewReader(header), c), first: true}
	return selected.service.NewConnection(auth.ContextWithUser(ctx, selected.id), replay, m)
}

type yjunitReplayConn struct {
	net.Conn
	reader io.Reader
	first  bool
}

func (c *yjunitReplayConn) Read(p []byte) (int, error) {
	if c.first {
		c.first = false
		return io.ReadFull(c.reader, p)
	}
	return c.reader.Read(p)
}

// simple-obfs HTTP server wrapper, compatible with obfs-local and Mihomo obfs.
// Read only a bounded HTTP header, then pass all remaining bytes unmodified.
// Host is camouflage, not authentication. The Shadowsocks key authenticates users.
func yjunitHTTP(c net.Conn, host string) (net.Conn, error) {
	reader := bufio.NewReaderSize(c, 8192)
	var raw bytes.Buffer
	for raw.Len() < 8192 {
		line, e := reader.ReadSlice('\n')
		if e != nil {
			return nil, e
		}
		if raw.Len()+len(line) > 8192 {
			return nil, errors.New("HTTP header too large")
		}
		raw.Write(line)
		if bytes.Equal(line, []byte("\r\n")) {
			break
		}
	}
	if !bytes.HasSuffix(raw.Bytes(), []byte("\r\n\r\n")) {
		return nil, errors.New("incomplete HTTP header")
	}
	req, e := http.ReadRequest(bufio.NewReader(bytes.NewReader(raw.Bytes())))
	if e != nil {
		return nil, e
	}
	requested := req.Host
	if h, _, e := net.SplitHostPort(requested); e == nil {
		requested = h
	}
	if req.Method != "GET" || req.Proto != "HTTP/1.1" || !strings.EqualFold(requested, host) || len(req.TransferEncoding) > 0 {
		return nil, errors.New("invalid HTTP camouflage")
	}
	return &yjunitHTTPConn{Conn: c, reader: reader}, nil
}

type yjunitHTTPConn struct {
	net.Conn
	reader  *bufio.Reader
	writeMu sync.Mutex
	sent    bool
}

func (c *yjunitHTTPConn) Read(p []byte) (int, error) { return c.reader.Read(p) }
func (c *yjunitHTTPConn) Write(p []byte) (int, error) {
	c.writeMu.Lock()
	defer c.writeMu.Unlock()
	if c.sent {
		return c.Conn.Write(p)
	}
	header := []byte("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
	packet := append(header, p...)
	offset := 0
	for offset < len(packet) {
		n, e := c.Conn.Write(packet[offset:])
		offset += n
		if e != nil {
			return max(0, offset-len(header)), e
		}
		if n == 0 {
			return max(0, offset-len(header)), io.ErrShortWrite
		}
	}
	c.sent = true
	return len(p), nil
}
