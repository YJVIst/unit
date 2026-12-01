package route

import (
	"context"
	"errors"
	"net"
	"regexp"
	"testing"
	"time"

	"github.com/sagernet/sing-box/adapter"
	"github.com/sagernet/sing/common/buf"
	M "github.com/sagernet/sing/common/metadata"
)

func TestYJunitManagedProtocols(t *testing.T) {
	t.Setenv("YJUNIT_ADMISSION_URL", "unix:///tmp/test.sock")
	for _, p := range []string{"vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic", "naive", "socks", "http", "mixed", "snell"} {
		if !yjunitManaged(adapter.InboundContext{Inbound: "node-1", InboundType: p}) {
			t.Fatal(p)
		}
		if yjunitManaged(adapter.InboundContext{Inbound: "local", InboundType: p}) {
			t.Fatal("unmanaged inbound", p)
		}
	}
	for _, p := range []string{"anytls", "shadowsocks", "shadowtls", "tun"} {
		if yjunitManaged(adapter.InboundContext{Inbound: "node-1", InboundType: p}) {
			t.Fatal("duplicate or out-of-scope guard", p)
		}
	}
	if yjunitRouteAdmit(context.Background(), adapter.InboundContext{}) == nil {
		t.Fatal("anonymous managed connection admitted")
	}
}

type auditPacketFixture struct {
	data   []byte
	closed bool
}

func (c *auditPacketFixture) ReadPacket(b *buf.Buffer) (M.Socksaddr, error) {
	_, err := b.Write(c.data)
	return M.Socksaddr{}, err
}
func (c *auditPacketFixture) WritePacket(*buf.Buffer, M.Socksaddr) error { return errors.New("unused") }
func (c *auditPacketFixture) Close() error                               { c.closed = true; return nil }
func (c *auditPacketFixture) LocalAddr() net.Addr                        { return &net.UDPAddr{} }
func (c *auditPacketFixture) SetDeadline(time.Time) error                { return nil }
func (c *auditPacketFixture) SetReadDeadline(time.Time) error            { return nil }
func (c *auditPacketFixture) SetWriteDeadline(time.Time) error           { return nil }
func TestYJunitPacketAuditBounded(t *testing.T) {
	for _, blocked := range []bool{false, true} {
		raw := &auditPacketFixture{data: []byte("allowed")}
		if blocked {
			raw.data = []byte("blocked payload")
		}
		conn := &yjunitAuditPacketConn{PacketConn: raw, patterns: []*regexp.Regexp{regexp.MustCompile("blocked")}, remaining: 16384}
		b := buf.NewSize(64)
		_, err := conn.ReadPacket(b)
		b.Release()
		if (err != nil) != blocked || raw.closed != blocked {
			t.Fatal("incorrect UDP audit result", blocked, err)
		}
		if !blocked {
			conn.remaining = 0
			raw.data = []byte("blocked payload")
			b = buf.NewSize(64)
			_, err = conn.ReadPacket(b)
			b.Release()
			if err != nil {
				t.Fatal("audit exceeded inspection budget")
			}
		}
	}
}
