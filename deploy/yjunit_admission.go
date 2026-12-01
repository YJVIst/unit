// YJunit authenticated admission; distributed under sing-box's GPL license.
package anytls

import (
	"bytes"
	"context"
	"crypto/x509"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
 "net"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"
)

// AnyTLS v2 reuses sessions with a 3-second SYN acknowledgement watcher.
// Reserve time to deliver a failure instead of letting it close the entire session.
const yjunitAnyTLSAdmissionTimeout = 2500 * time.Millisecond

var yjunitClient = &http.Client{
	Timeout:       5 * time.Second,
	CheckRedirect: func(_ *http.Request, _ []*http.Request) error { return http.ErrUseLastResponse },
}
// Local relay is available only through an explicitly configured private Unix socket.
var yjunitSocketClient = &http.Client{
 Timeout: 2 * time.Second,
 CheckRedirect: func(_ *http.Request, _ []*http.Request) error { return http.ErrUseLastResponse },
 Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn,error) {
  return (&net.Dialer{}).DialContext(ctx,"unix",os.Getenv("YJUNIT_ADMISSION_SOCKET"))
 }},
}
var errYJunitDenied = errors.New("YJunit device admission denied: authorization or device limit")

func yjunitAdmit(ctx context.Context, user, ip string) error {
	endpoint := os.Getenv("YJUNIT_ADMISSION_URL")
	if endpoint == "" {
		return nil
	}
	parsed, err := url.Parse(endpoint)
	if err != nil || parsed.Scheme != "https" || parsed.Host == "" || parsed.User != nil {
		return errors.New("YJunit device admission unavailable: invalid controller endpoint")
	}
	if !strings.HasPrefix(user, "g-") {
		return errors.New("YJunit device admission unavailable: invalid user identity")
	}
	parts := strings.Split(strings.TrimPrefix(user, "g-"), "-n-")
	if len(parts) != 2 {
		return errors.New("YJunit device admission unavailable: invalid user identity")
	}
	grant, err := strconv.ParseInt(parts[0], 10, 64)
	if err != nil || grant <= 0 {
		return errors.New("YJunit device admission unavailable: invalid user identity")
	}
	nodePart := strings.Split(parts[1], "-m-")
	if len(nodePart) != 2 {
		return errors.New("YJunit device admission unavailable: invalid user identity")
	}
	node, err := strconv.ParseInt(nodePart[0], 10, 64)
	if err != nil || node <= 0 {
		return errors.New("YJunit device admission unavailable: invalid user identity")
	}
	body, _ := json.Marshal(map[string]any{"grant_id": grant, "node_id": node, "ip": ip})
	// A retry repeats the same user/node/IP admission. It never grants access locally,
	// caches permission, changes identity, or extends beyond this bounded request.
	ctx, cancel := context.WithTimeout(ctx, 8*time.Second)
	defer cancel()
	for attempt := 0; attempt < 2; attempt++ {
		retry, err := yjunitAdmissionAttempt(ctx, endpoint, body)
		if err == nil || !retry || attempt == 1 || ctx.Err() != nil {
			return err
		}
		timer := time.NewTimer(100 * time.Millisecond)
		select {
		case <-ctx.Done():
			timer.Stop()
			return errors.New("YJunit device admission unavailable: request cancelled or timed out")
		case <-timer.C:
		}
	}
	return errors.New("YJunit device admission unavailable: controller failure")
}

func yjunitAdmissionAttempt(ctx context.Context, endpoint string, body []byte) (bool, error) {
	client := yjunitClient
 if path:=os.Getenv("YJUNIT_ADMISSION_SOCKET");path!="" {
  if !strings.HasPrefix(path,"/") {return false, errors.New("YJunit device admission unavailable: invalid relay socket")}
  client=yjunitSocketClient
  endpoint="http://localhost/admit"
 }
 req, err := http.NewRequestWithContext(ctx, "POST", endpoint, bytes.NewReader(body))
	if err != nil {
		return false, errors.New("YJunit device admission unavailable: invalid request")
	}
	req.Header.Set("Authorization", "Bearer "+os.Getenv("YJUNIT_AGENT_TOKEN"))
	req.Header.Set("Content-Type", "application/json")
	resp, err := client.Do(req)
	if err != nil {
		var unknown x509.UnknownAuthorityError
		var hostname x509.HostnameError
		var invalid x509.CertificateInvalidError
		if errors.As(err, &unknown) || errors.As(err, &hostname) || errors.As(err, &invalid) {
			return false, errors.New("YJunit device admission unavailable: controller TLS verification failed")
		}
		if ctx.Err() != nil {
			return false, errors.New("YJunit device admission unavailable: request cancelled or timed out")
		}
		return true, errors.New("YJunit device admission unavailable: controller connection failed or timed out")
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
		retry := resp.StatusCode == 408 || resp.StatusCode == 502 || resp.StatusCode == 503 || resp.StatusCode == 504
		return retry, fmt.Errorf("YJunit device admission unavailable: controller HTTP %d", resp.StatusCode)
	}
	var result struct {
		Allowed *bool `json:"allowed"`
	}
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 4097))
	if err != nil {
		return true, errors.New("YJunit device admission unavailable: incomplete controller response")
	}
	if len(raw) > 4096 || json.Unmarshal(raw, &result) != nil || result.Allowed == nil {
		return false, errors.New("YJunit device admission unavailable: invalid controller response")
	}
	if !*result.Allowed {
		return false, errYJunitDenied
	}
	return false, nil
}
