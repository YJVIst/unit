package shadowsocks

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/base64"
	"fmt"
	"io"
	"net"
	"strings"
	"sync"
	"testing"
	"time"

	obfs "github.com/sagernet/sing-box/transport/simple-obfs"
	SS "github.com/sagernet/sing-shadowsocks"
	S22 "github.com/sagernet/sing-shadowsocks/shadowaead_2022"
	"github.com/sagernet/sing/common/auth"
	M "github.com/sagernet/sing/common/metadata"
	N "github.com/sagernet/sing/common/network"
)

type ssTestHandler struct{ user chan multiUser }

func (h *ssTestHandler) NewConnection(ctx context.Context, c net.Conn, _ M.Metadata) error {
	defer c.Close()
	id, ok := auth.UserFromContext[multiUser](ctx)
	if !ok {
		return errYJunitSS
	}
	h.user <- id
	p := make([]byte, 4096)
	if _, e := io.ReadFull(c, p); e != nil {
		return e
	}
	_, e := c.Write(p)
	return e
}
func (h *ssTestHandler) NewPacketConnection(context.Context, N.PacketConn, M.Metadata) error {
	return errYJunitSS
}
func (h *ssTestHandler) NewError(context.Context, error) {}

type ssCapture struct {
	net.Conn
	mu   sync.Mutex
	wire []byte
}

func (c *ssCapture) Write(p []byte) (int, error) {
	c.mu.Lock()
	c.wire = append(c.wire, p...)
	c.mu.Unlock()
	return c.Conn.Write(p)
}
func ssExchange(t *testing.T, s SS.MultiService[multiUser], method, password string, httpMode bool, want int) []byte {
	t.Helper()
	server, client := net.Pipe()
	defer server.Close()
	defer client.Close()
	server.SetDeadline(time.Now().Add(5 * time.Second))
	client.SetDeadline(time.Now().Add(5 * time.Second))
	result := make(chan error, 1)
	go func() {
		var c net.Conn = server
		var err error
		if httpMode {
			c, err = yjunitHTTP(c, "example.com")
			if err != nil {
				result <- err
				return
			}
		}
		c = &yjunitReplayConn{Conn: c, reader: c, first: true}
		result <- s.NewConnection(context.Background(), c, M.Metadata{})
	}()
	cap := &ssCapture{Conn: client}
	var wire net.Conn = cap
	if httpMode {
		wire = obfs.NewHTTPObfs(wire, "example.com", "8388")
	}
	m, err := S22.NewWithPassword(method, password, nil)
	if err != nil {
		t.Fatal(err)
	}
	c := m.DialEarlyConn(wire, M.Socksaddr{Fqdn: "example.test", Port: 80})
	payload := bytes.Repeat([]byte("x"), 4096)
	if _, err = c.Write(payload); err != nil {
		t.Fatal(err)
	}
	got := make([]byte, len(payload))
	if _, err = io.ReadFull(c, got); err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(payload, got) {
		t.Fatal("corrupt payload")
	}
	c.Close()
	if err = <-result; err != nil {
		t.Fatal(err)
	}
	return cap.wire
}
func TestYJunitSS2022MultiUserAndHTTP(t *testing.T) {
	for _, method := range S22.List {
		for _, httpMode := range []bool{false, true} {
			t.Run(method+map[bool]string{false: "-none", true: "-http"}[httpMode], func(t *testing.T) {
				size := 32
				if strings.Contains(method, "aes-128") {
					size = 16
				}
				serverKey := make([]byte, size)
				rand.Read(serverKey)
				handler := &ssTestHandler{user: make(chan multiUser, 2)}
				var service SS.MultiService[multiUser]
				var err error
				if strings.Contains(method, "chacha") {
					service = &yjunitChaCha{handler: handler, timeout: 60}
				} else {
					service, err = S22.NewMultiService[multiUser](method, serverKey, 60, handler, nil)
					if err != nil {
						t.Fatal(err)
					}
				}
				keys := make([][]byte, 1000)
				ids := make([]multiUser, 1000)
				for i := range ids {
					ids[i] = multiUser{index: i, name: fmt.Sprint("grant-", i)}
					keys[i] = make([]byte, size)
					rand.Read(keys[i])
				}
				if err = service.UpdateUsers(ids, keys); err != nil {
					t.Fatal(err)
				}
				for _, i := range []int{0, 999} {
					password := base64.StdEncoding.EncodeToString(keys[i])
					if !strings.Contains(method, "chacha") {
						password = base64.StdEncoding.EncodeToString(serverKey) + ":" + password
					}
					ssExchange(t, service, method, password, httpMode, i)
					if got := <-handler.user; got != ids[i] {
						t.Fatal("wrong accounting identity", got, i)
					}
				}
			})
		}
	}
}
func TestYJunitChaChaRejectAndReplay(t *testing.T) {
	key := make([]byte, 32)
	rand.Read(key)
	handler := &ssTestHandler{user: make(chan multiUser, 1)}
	service := &yjunitChaCha{handler: handler, timeout: 60}
	service.UpdateUsers([]multiUser{{index: 42, name: "grant-42"}}, [][]byte{key})
	wire := ssExchange(t, service, "2022-blake3-chacha20-poly1305", base64.StdEncoding.EncodeToString(key), false, 42)
	<-handler.user
	reject := func(raw []byte) {
		t.Helper()
		server, client := net.Pipe()
		defer server.Close()
		defer client.Close()
		server.SetDeadline(time.Now().Add(time.Second))
		done := make(chan error, 1)
		go func() { done <- service.NewConnection(context.Background(), server, M.Metadata{}); server.Close() }()
		client.Write(raw)
		if e := <-done; e == nil {
			t.Fatal("accepted invalid/replayed credential")
		}
	}
	reject(wire)
	changed := append([]byte(nil), wire...)
	changed[40] ^= 1
	reject(changed)
	service.UpdateUsers(nil, nil)
	reject(wire)
}
func TestYJunitHTTPHostAndBounds(t *testing.T) {
	for _, head := range []string{"GET / HTTP/1.1\r\nHost: wrong.test\r\n\r\n", "GET / HTTP/1.1\r\nHost: example.com\r\nX: " + strings.Repeat("x", 9000) + "\r\n\r\n", "GET / HTTP/1.1\r\nHost: example.com\r\nTransfer-Encoding: chunked\r\n\r\n"} {
		server, client := net.Pipe()
		done := make(chan error, 1)
		go func() { _, e := yjunitHTTP(server, "example.com"); done <- e; server.Close() }()
		client.Write([]byte(head))
		if e := <-done; e == nil {
			t.Fatal("accepted invalid HTTP header")
		}
		client.Close()
	}
}
func TestYJunitHTTPFragmentation(t *testing.T) {
	server, client := net.Pipe()
	defer client.Close()
	defer server.Close()
	done := make(chan error, 1)
	go func() {
		c, e := yjunitHTTP(server, "example.com")
		if e == nil {
			p := make([]byte, 5)
			_, e = io.ReadFull(c, p)
			if string(p) != "hello" {
				e = errYJunitSS
			}
		}
		done <- e
	}()
	for _, b := range []byte("GET / HTTP/1.1\r\nHost: example.com:8388\r\nContent-Length: 5\r\n\r\nhello") {
		client.Write([]byte{b})
	}
	if e := <-done; e != nil {
		t.Fatal(e)
	}
}
