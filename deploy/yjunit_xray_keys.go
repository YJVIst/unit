// Copyright YJunit contributors. MIT licensed integration with MPL-2.0 Xray.
package all

import (
	"crypto/ecdh"
	"crypto/mlkem"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"github.com/xtls/xray-core/main/commands/base"
	"io"
	"os"
)

// Secrets are read on stdin, never through process arguments or environment.
var cmdYJunitKeypair = &base.Command{UsageLine: "{{.Exec}} yjunit-keypair", Short: "YJunit private key derivation over stdin", Run: func(_ *base.Command, _ []string) {
	fail := func() { os.Stderr.WriteString("invalid YJunit key request\n"); os.Exit(1) }
	var request struct {
		Kind    string `json:"kind"`
		Private string `json:"private"`
	}
	raw, err := io.ReadAll(io.LimitReader(os.Stdin, 4097))
	if err != nil || len(raw) > 4096 || json.Unmarshal(raw, &request) != nil {
		fail()
		return
	}
	var private, public []byte
	if request.Private != "" {
		private, err = base64.RawURLEncoding.DecodeString(request.Private)
		if err != nil {
			fail()
			return
		}
	}
	switch request.Kind {
	case "x25519":
		var key *ecdh.PrivateKey
		if len(private) == 0 {
			key, err = ecdh.X25519().GenerateKey(rand.Reader)
		} else {
			key, err = ecdh.X25519().NewPrivateKey(private)
		}
		if err != nil {
			fail()
			return
		}
		private = key.Bytes()
		public = key.PublicKey().Bytes()
	case "mlkem768":
		var key *mlkem.DecapsulationKey768
		if len(private) == 0 {
			key, err = mlkem.GenerateKey768()
		} else {
			key, err = mlkem.NewDecapsulationKey768(private)
		}
		if err != nil {
			fail()
			return
		}
		private = key.Bytes()
		public = key.EncapsulationKey().Bytes()
	default:
		fail()
		return
	}
	json.NewEncoder(os.Stdout).Encode(map[string]string{"private": base64.RawURLEncoding.EncodeToString(private), "public": base64.RawURLEncoding.EncodeToString(public)})
}}
