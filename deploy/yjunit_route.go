// YJunit managed node admission. Distributed under sing-box's GPL license.
package route

import (
	"context"
	"errors"
	"github.com/sagernet/sing-box/adapter"
	"github.com/sagernet/sing/common/buf"
	M "github.com/sagernet/sing/common/metadata"
	N "github.com/sagernet/sing/common/network"
	"os"
	"regexp"
	"strings"
)

// Existing AnyTLS and SS retain their protocol-local checks. ShadowTLS is
// checked after detouring into its authenticated SS payload, preserving IP.
func yjunitManaged(metadata adapter.InboundContext) bool {
	if os.Getenv("YJUNIT_ADMISSION_URL") == "" || !strings.HasPrefix(metadata.Inbound, "node-") {
		return false
	}
	switch metadata.InboundType {
	case "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic", "naive", "socks", "http", "mixed", "snell":
		return true
	}
	return false
}

func yjunitRouteAdmit(ctx context.Context, metadata adapter.InboundContext) error {
	// Empty users must never turn a managed SOCKS/HTTP/Snell node into an open proxy.
	if metadata.User == "" {
		return errors.New("YJunit managed node requires an authenticated user")
	}
	return yjunitAdmit(ctx, metadata.User, metadata.Source.Addr.Unmap().String())
}

func yjunitPacketFilter(conn N.PacketConn, user string) N.PacketConn {
	parts := strings.Split(user, "-n-")
	if len(parts) != 2 {
		return conn
	}
	patterns := yjunitPatterns[strings.Split(parts[1], "-m-")[0]]
	if len(patterns) == 0 {
		return conn
	}
	return &yjunitAuditPacketConn{PacketConn: conn, patterns: patterns, remaining: 16384}
}

type yjunitAuditPacketConn struct {
	N.PacketConn
	patterns  []*regexp.Regexp
	remaining int
}

func (c *yjunitAuditPacketConn) ReadPacket(buffer *buf.Buffer) (M.Socksaddr, error) {
	destination, err := c.PacketConn.ReadPacket(buffer)
	if err != nil || c.remaining <= 0 {
		return destination, err
	}
	data := buffer.Bytes()
	if len(data) > c.remaining {
		data = data[:c.remaining]
	}
	c.remaining -= len(data)
	for _, pattern := range c.patterns {
		if pattern.Match(data) {
			c.PacketConn.Close()
			return M.Socksaddr{}, errors.New("YJunit content rule rejected packet connection")
		}
	}
	return destination, nil
}
