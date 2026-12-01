package anytls

import (
	"bytes"
	"io"
	"net"
	"regexp"
	"strings"
	"testing"
)

func TestSplitPayload(t *testing.T) {
	a, b := net.Pipe()
	defer a.Close()
	defer b.Close()
	c := &yjunitAuditConn{Conn: a, patterns: []*regexp.Regexp{regexp.MustCompile("BitTorrent protocol")}}
	go func() { defer b.Close(); b.Write([]byte("BitTorrent ")); b.Write([]byte("protocol")) }()
	got, err := io.ReadAll(c)
	if err == nil || !strings.Contains(err.Error(), "rejected") {
		t.Fatal("signature not rejected", err)
	}
	if bytes.Contains(got, []byte("protocol")) {
		t.Fatal("matched bytes forwarded")
	}
}
func TestNormalAndBound(t *testing.T) {
	for _, data := range [][]byte{[]byte("normal HTTP request"), append(bytes.Repeat([]byte("A"), 16384), []byte("BitTorrent protocol")...)} {
		a, b := net.Pipe()
		c := &yjunitAuditConn{Conn: a, patterns: []*regexp.Regexp{regexp.MustCompile("BitTorrent protocol")}}
		go func() { defer b.Close(); b.Write(data) }()
		got, err := io.ReadAll(c)
		a.Close()
		if err != nil || !bytes.Equal(got, data) {
			t.Fatal("ordinary or out-of-window data altered", err)
		}
	}
}
func TestRegexSyntax(t *testing.T) {
	for _, p := range []string{`(torrent|\.torrent|peer_id=|announce|info_hash|get_peers|find_node|BitTorrent|announce_peer|protocol|announce\.php\?passkey=)`, `BitTorrent protocol`, `(.*\.||)(example|test)\.(org|com|net)`} {
		if _, err := regexp.Compile(p); err != nil {
			t.Fatal(err)
		}
	}
}
