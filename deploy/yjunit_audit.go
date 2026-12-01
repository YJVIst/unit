// YJunit addition, distributed under sing-box's GPL license.
package anytls

import (
	"encoding/json"
	"fmt"
	"io"
	"net"
	"os"
	"regexp"
	"strings"
)

// Compile once at core start (including `check`); Go regexp has no exponential backtracking.
var yjunitPatterns = yjunitLoadPatterns()

func yjunitLoadPatterns() map[string][]*regexp.Regexp {
	result := make(map[string][]*regexp.Regexp)
	path := os.Getenv("YJUNIT_AUDIT_FILE")
	if path == "" {
		return result
	}
	f, err := os.Open(path)
	if err != nil {
		panic("YJunit audit file unavailable")
	}
	defer f.Close()
	var raw map[string][]string
	if err = json.NewDecoder(io.LimitReader(f, 2<<20)).Decode(&raw); err != nil {
		panic("YJunit audit file invalid")
	}
	for node, patterns := range raw {
		if len(patterns) > 64 {
			panic("YJunit too many audit patterns")
		}
		for _, pattern := range patterns {
			if len(pattern) > 2048 {
				panic("YJunit audit pattern too long")
			}
			re, err := regexp.Compile(pattern)
			if err != nil {
				panic("YJunit audit regex invalid")
			}
			result[node] = append(result[node], re)
		}
	}
	return result
}
func yjunitFilter(conn net.Conn, user string) net.Conn {
	parts := strings.Split(user, "-n-")
	if len(parts) != 2 {
		return conn
	}
	node := strings.Split(parts[1], "-m-")[0]
	patterns := yjunitPatterns[node]
	if len(patterns) == 0 {
		return conn
	}
	return &yjunitAuditConn{Conn: conn, patterns: patterns}
}

// Inspect only the first 16 KiB of the decoded outgoing stream. No content is logged.
// This detects plaintext signatures, including patterns split across reads, not encrypted application payloads.
// Previously forwarded prefix bytes cannot be recalled when a later read completes a match.
type yjunitAuditConn struct {
	net.Conn
	patterns []*regexp.Regexp
	prefix   []byte
	finished bool
}

func (c *yjunitAuditConn) Read(p []byte) (int, error) {
	n, err := c.Conn.Read(p)
	if n > 0 && !c.finished {
		keep := n
		if keep > 16384-len(c.prefix) {
			keep = 16384 - len(c.prefix)
		}
		c.prefix = append(c.prefix, p[:keep]...)
		for _, re := range c.patterns {
			if re.Match(c.prefix) {
				c.Conn.Close()
				return 0, fmt.Errorf("YJunit content rule rejected connection")
			}
		}
		if len(c.prefix) >= 16384 {
			c.finished = true
			c.prefix = nil
		}
	}
	return n, err
}
